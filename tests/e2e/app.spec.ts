import fs from "node:fs";
import path from "node:path";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { chooseHarness, commandChat, expectDraft, newChat, openChat, openIsland, openSettings, pickOption, selectField, send, sendAndWait, showSidebar, signInAndOpen, useProjectsView } from "./helpers.js";
import { isolatedTest } from "./isolated-fixture.js";

const status = (page: Page) => page.getByTestId("chat-status");
const answers = (page: Page) => page.getByTestId("answer");
const prompts = (page: Page) => page.getByTestId("user-prompt");

async function assertSolidStickyPrompt(page: Page): Promise<void> {
  // The prompt stays opaque and unblurred, while its fade begins below the bar's height.
  const bar = page.getByRole("button", { name: /^Back to prompt #1:/ });
  const wrap = page.locator(".conversation-wrap");
  const barBox = await bar.boundingBox();
  expect(barBox).not.toBeNull();
  await expect.poll(() => wrap.evaluate((el) => getComputedStyle(el, "::before").top)).toBe(`${Math.round(barBox!.height)}px`);
  await expect.poll(() => wrap.evaluate((el) => getComputedStyle(el, "::before").height)).toBe("40px");
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await expect.poll(async () => bar.evaluate((el) => {
      const actual = getComputedStyle(el).backgroundColor;
      const expected = getComputedStyle(document.documentElement).getPropertyValue("--bg").trim().match(/^#([a-f\d]{6})$/i);
      if (!expected) return false;
      const rgb = expected[1]!.match(/.{2}/g)!.map((hex) => parseInt(hex, 16));
      return actual === `rgb(${rgb.join(", ")})`;
    })).toBe(true);
    await expect(bar).toHaveCSS("backdrop-filter", "none");
    for (const pseudo of ["before", "after"] as const) {
      await expect(bar).toHaveCSS("box-shadow", "none", { pseudo });
    }
  }
}
/** Open a finished turn's "Worked for …" fold. */
async function openFold(page: Page, index = -1) {
  const cards = page.locator(".process-card");
  const card = index < 0 ? cards.last() : cards.nth(index);
  // A single settled call is its own card, with no header to open.
  if (await card.evaluate((el) => el.classList.contains("is-single"))) return;
  const toggle = card.getByTestId("process-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
}

/**
 * The context panel's open Todos card measures like its own rows: every row the same height, the last one with the padding a
 * middle row has, and clear of the card's clipped foot — the group's `overflow: hidden` cuts its 12px radius over
 * whatever reaches its bottom edge, and a flat list with no bottom padding ended exactly there.
 */
async function expectTodoRowsInFoot(stack: Locator): Promise<void> {
  // A card that has just unfolded clips its rows at the moving edge, so the foot is measured once it has stopped.
  await expect(stack.locator(".stack-group.is-open > .collapse")).toHaveClass(/is-settled/);
  const card = await stack.evaluate((el) => {
    const group = el.querySelector<HTMLElement>(".stack-group.is-open");
    if (!group) throw new Error("no open group");
    const box = group.getBoundingClientRect();
    // The inner edge the group's radius clips against: its own border is part of the card, not of the foot.
    const innerBottom = box.bottom - (Number.parseFloat(getComputedStyle(group).borderBottomWidth) || 0);
    const rows = [...group.querySelectorAll<HTMLElement>(".todo-row")].map((row) => {
      const rect = row.getBoundingClientRect();
      const style = getComputedStyle(row);
      return {
        height: rect.height,
        padTop: style.paddingTop,
        padBottom: style.paddingBottom,
        iconBottom: row.querySelector(".stack-icon")!.getBoundingClientRect().bottom,
        textBottom: row.querySelector(".stack-text")!.getBoundingClientRect().bottom,
        gap: innerBottom - rect.bottom,
      };
    });
    return { innerBottom, rows };
  });
  expect(card.rows.length).toBeGreaterThan(1);
  const middle = card.rows[1]!;
  const last = card.rows.at(-1)!;
  for (const row of card.rows) expect(Math.abs(row.height - middle.height)).toBeLessThanOrEqual(0.5);
  expect(last.padTop).toBe(middle.padTop);
  expect(last.padBottom).toBe(middle.padBottom);
  // Real space under the row, not a hairline: at least the padding a middle row has under its text, and enough that
  // the card's bottom radius cannot touch the row's box, its icon, or its words.
  expect(last.gap).toBeGreaterThan(1);
  expect(last.gap).toBeGreaterThanOrEqual(Number.parseFloat(middle.padBottom));
  expect(Math.max(last.iconBottom, last.textBottom)).toBeLessThan(card.innerBottom - 1);
}

/**
 * A box that has stopped moving. The dock's cards fold on a spring when a run ends, so a head's box read the moment
 * the chat turns Idle is one of the moving frames: a pointer aimed at it lands where the card no longer is.
 */
async function settledBox(locator: Locator, timeout = 4_000): Promise<{ x: number; y: number; width: number; height: number }> {
  const deadline = Date.now() + timeout;
  let last = await locator.boundingBox();
  while (Date.now() < deadline && last) {
    await locator.page().waitForTimeout(100);
    const next = await locator.boundingBox();
    if (next && Math.abs(next.y - last.y) < 0.5 && Math.abs(next.width - last.width) < 0.5 && Math.abs(next.height - last.height) < 0.5) return next;
    last = next;
  }
  if (!last) throw new Error("the element has no box");
  return last;
}

test("the chat header is one row: project / title, then state, then harness", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.setViewportSize({ width: 1280, height: 720 });
  await expect(page.locator(".chat-header")).toHaveJSProperty("offsetHeight", 44);
  const classes = async (selector: string) => page.locator(selector).evaluateAll((elements) => elements.map((el) => Array.from(el.classList)));
  expect(await classes(".chat-title > .chat-path, .chat-title > .chat-crumb-sep, .chat-title > h1, .chat-title > .chat-sub")).toEqual([["chat-path", "chat-path-link"], ["chat-crumb-sep"], [], ["chat-sub"]]);
  const subParts = await page.locator(".chat-sub").evaluate((el) => Array.from(el.children, (child) => child.className));
  expect(subParts[0]).toContain("status status-idle");
  expect(subParts[1]).toBe("badge badge-harness");
  for (const width of [1280, 320]) {
    await page.setViewportSize({ width, height: 720 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
  }
});

test("the short project keeps its word while the title yields at 720px", async ({ page }) => {
  await page.setViewportSize({ width: 1360, height: 900 });
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask to approve the background tool call with a deliberately long title");
  await expect(status(page)).toHaveText("Needs you");
  const measure = (selector: string) => page.locator(selector).evaluate((el) => {
    const range = document.createRange();
    range.selectNodeContents(el);
    const ink = range.getBoundingClientRect();
    const box = el.getBoundingClientRect();
    return { text: el.textContent, client: el.clientWidth, inkWidth: ink.width, inkRight: ink.right, boxRight: box.right, width: box.width };
  });
  const wideTitle = await measure(".chat-title h1");
  await page.setViewportSize({ width: 720, height: 900 });
  await page.locator(".chat-header").screenshot({ path: "test-results/header-project-720.png" });
  const project = page.locator(".chat-path");
  await expect(project).toHaveText("alpha");
  const crumb = await measure(".chat-path");
  const title = await measure(".chat-title h1");
  expect(crumb.text).toBe("alpha");
  expect(crumb.inkRight, JSON.stringify(crumb)).toBeLessThanOrEqual(crumb.boxRight + 0.5);
  expect(title.client).toBeLessThan(title.inkWidth);
  expect(title.client).toBeLessThan(wideTitle.client);
  await page.locator(".chat-header").screenshot({ path: "test-results/header-project-720.png" });
  const geometry = await page.locator(".chat-title").evaluate((el) => {
    const actions = el.parentElement?.querySelector(".head-actions")?.getBoundingClientRect();
    return { titleRight: el.getBoundingClientRect().right, actionsLeft: actions?.left ?? 0, documentWidth: document.documentElement.scrollWidth, viewportWidth: window.innerWidth };
  });
  expect(geometry.titleRight).toBeLessThanOrEqual(geometry.actionsLeft - 16);
  expect(geometry.documentWidth).toBeLessThanOrEqual(geometry.viewportWidth);
});

test("every word in the header sits on one baseline", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask");
  await expect(status(page)).toHaveText("Needs you");
  await page.setViewportSize({ width: 1280, height: 720 });
  const probes = await page.locator(".chat-title .chat-path, .chat-title h1, [data-testid=chat-status] > span, .chat-sub .badge-harness").evaluateAll((elements) => elements.map((el) => {
    const probe = document.createElement("span");
    probe.style.display = "inline-block";
    probe.style.width = "0";
    probe.style.height = "0";
    el.append(probe);
    const bottom = probe.getBoundingClientRect().bottom;
    probe.remove();
    return bottom;
  }));
  expect(Math.max(...probes) - Math.min(...probes)).toBeLessThanOrEqual(0.5);
  await page.setViewportSize({ width: 390, height: 844 });
  const phone = await page.locator(".chat-title .chat-path, [data-testid=chat-status] > span, .chat-sub .badge-harness").evaluateAll((elements) => elements.map((el) => {
    const probe = document.createElement("span");
    probe.style.display = "inline-block";
    probe.style.width = "0";
    probe.style.height = "0";
    el.append(probe);
    const bottom = probe.getBoundingClientRect().bottom;
    probe.remove();
    return bottom;
  }));
  expect(Math.max(...phone) - Math.min(...phone), `phone probe bottoms: ${phone.join(", ")}`).toBeLessThanOrEqual(0.5);
  const h1 = await page.locator(".chat-title h1").boundingBox();
  const path = await page.locator(".chat-title .chat-path").boundingBox();
  expect(h1!.y + h1!.height).toBeLessThanOrEqual(path!.y);
});

test("the header's controls share one height and centre", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "edit");
  await expect(page.getByRole("button", { name: /^Review 1$/ })).toBeVisible();
  await expect(page.locator(".chat-header .head-actions button:visible")).toHaveCount(8);
  const header = (await page.locator(".chat-header").boundingBox())!;
  for (const button of await page.locator(".chat-header .head-actions button:visible").all()) {
    const box = (await button.boundingBox())!;
    expect(box.height).toBe(32);
    expect(Math.abs(box.y + box.height / 2 - (header.y + header.height / 2))).toBeLessThanOrEqual(0.5);
  }
});

test("the harness word gives way first", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const harness = page.locator(".chat-sub .badge-harness");
  await page.setViewportSize({ width: 700, height: 720 });
  await expect(harness).toBeHidden();
  await expect(harness).toHaveText("Fake");
  await page.setViewportSize({ width: 1280, height: 720 });
  await expect(harness).toBeVisible();
});
test("a full child header keeps its status and actions clear at every width", async ({ page, context }) => {
  await page.setViewportSize({ width: 1360, height: 900 });
  await signInAndOpen(page, "beta");
  await send(page, "delegate a slow task to another agent");
  await openIsland(page, "Activity");
  const row = page.getByRole("list", { name: "Delegated tasks" }).getByTestId("task-row");
  await expect(row.getByRole("button", { name: "Open" })).toBeEnabled({ timeout: 15_000 });
  await row.getByRole("button", { name: "Open" }).click();
  const chip = page.getByRole("region", { name: "Chat beside" }).getByRole("button", { name: /^Delegated by / });
  await expect(chip).toBeVisible();
  await page.getByRole("region", { name: "Chat beside" }).getByRole("button", { name: "Make main" }).click();
  await expect(page.locator(".chat-header .badge-lineage")).toBeVisible();
  // One page moved the child from its side pane to its main one: still one device, until another opens it.
  await expect(page.getByTestId("chat-viewers")).toHaveCount(0);
  const other = await context.newPage();
  await other.goto(page.url());
  await expect(page.getByTestId("chat-viewers")).toHaveText("2", { timeout: 15_000 });
  const measure = async () => {
    await expect.poll(() => page.locator(".chat-title").evaluate((el) => {
      const actions = el.parentElement?.querySelector(".head-actions")?.getBoundingClientRect();
      return actions !== undefined && el.getBoundingClientRect().right <= actions.left - 16;
    })).toBe(true);
  };
  await measure();
  await page.locator(".chat-header > .head-actions").getByRole("button", { name: "Close the chat beside" }).click();
  await expect(page.getByRole("region", { name: "Chat beside" })).toHaveCount(0);
  await sendAndWait(page, "edit");
  await expect(page.getByRole("button", { name: /^Review 1$/ })).toBeVisible();
  // The overview response is the app's only source for an agent-set status, so stub that metadata in the same way as
  // the sidebar's agent-status specs. Lineage, Review and two viewers above all come from real fake-harness runs.
  const chatId = page.url().match(/#chat=([^&]+)/)?.[1];
  expect(chatId).toBeTruthy();
  await page.route("**/api/sessions*", async (route) => {
    if (route.request().method() !== "GET") return route.continue();
    const response = await route.fetch();
    const body = await response.json() as { sessions: { liveChatId?: string; agentStatus?: unknown }[] };
    await route.fulfill({ response, json: { ...body, sessions: body.sessions.map((s) => s.liveChatId === chatId ? { ...s, agentStatus: { state: "review", comment: "Reviewing the diff against the specification before committing", at: Date.now() } } : s) } });
  });
  await page.reload();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  await expect(page.locator(".chat-agent-status")).toContainText("Reviewing the diff");
  await expect(page.locator(".badge-lineage")).toBeVisible();
  const baseline = await page.locator(".chat-title .chat-path, .chat-title h1, [data-testid=chat-status], .chat-sub .badge-harness, .badge-lineage").evaluateAll((els) => els.map((el) => {
    const probe = document.createElement("span");
    probe.style.display = "inline-block";
    probe.style.width = "0";
    probe.style.height = "0";
    el.append(probe);
    const bottom = probe.getBoundingClientRect().bottom;
    probe.remove();
    return bottom;
  }));
  expect(Math.max(...baseline) - Math.min(...baseline)).toBeLessThanOrEqual(0.5);
  await page.emulateMedia({ media: "screen", reducedMotion: "reduce" });
  for (const width of [1360, 980, 720, 390]) {
    await page.setViewportSize({ width, height: 900 });
    const client = await context.newCDPSession(page);
    await client.send("Emulation.setTouchEmulationEnabled", { enabled: width === 390, maxTouchPoints: 1 });
    await page.mouse.move(0, 700);
    await expect(page.locator(".chat-header .badge-lineage")).toBeVisible();
    expect((await page.locator(".badge-lineage").boundingBox())!.height).toBeGreaterThanOrEqual(24);
    await measure();
  }
  await other.close();
});


test("this machine opens straight into the app: no token, no sign-in", async ({ page }) => {
  await page.goto("/");
  // The start screen: a box to type in, no sign-in on this machine.
  await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Folder: / })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Sign in" })).toHaveCount(0);
  const res = await page.request.get("/api/bootstrap");
  expect(res.status()).toBe(200);
  expect((await res.json()).auth.mode).toBe("local");
  await expect(page.getByRole("button", { name: "Settings", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Sign out" })).toHaveCount(0);
});

test("settings opens from the sidebar gear and shows pairing plus the server", async ({ page }) => {
  await signInAndOpen(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings).toBeVisible();
  await expect(settings.getByRole("button", { name: "Pair phone" })).toBeVisible();
  // The look controls live in the Appearance section of the rail.
  await settings.getByRole("tab", { name: "Appearance", exact: true }).click();
  await expect(settings.getByRole("button", { name: "Theme", exact: true })).toBeVisible();
  await expect(settings.getByRole("slider", { name: "Chat text size" })).toBeVisible();
  // The e2e server runs without a settings folder, so the server section is read-only.
  await expect(settings).toContainText("nothing to save to");
  await page.keyboard.press("Escape");
  await expect(settings).toBeHidden();
});

test("a slow settings chunk leaves the main column where it was", async ({ page }) => {
  // The dialog is lazy; its loader sits in the app grid, and as a plain block it once took a cell and pushed <main> under the sidebar.
  await page.route(/SettingsDialog-.*\.js$/, async (route) => {
    await new Promise((r) => setTimeout(r, 1500));
    await route.continue();
  });
  await page.goto("/");
  await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
  await showSidebar(page);
  const main = page.locator("main.main");
  const before = await main.boundingBox();
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("status", { name: "Opening settings…" })).toBeVisible();
  const during = await main.boundingBox();
  expect(during?.x).toBe(before?.x);
  expect(during?.y).toBe(before?.y);
  expect(during?.width).toBe(before?.width);
  await expect(page.getByRole("dialog", { name: "Settings" })).toBeVisible();
});

test("the status bar is off unless Settings asks for it", async ({ page }) => {
  await signInAndOpen(page);
  const bar = page.locator(".status-bar");
  await expect(bar).toBeHidden();
  // Settings' show_status_bar reaches the page in the bootstrap. The e2e server's
  // config.yml is read-only, so the flag arrives stubbed here; the file's round trip
  // is settings.test.ts's.
  await page.route("**/api/bootstrap", async (route) => {
    const res = await route.fetch();
    const body = (await res.json()) as { ui: Record<string, unknown> };
    await route.fulfill({ response: res, json: { ...body, ui: { ...body.ui, showStatusBar: true } } });
  });
  await page.reload();
  await expect(bar).toBeVisible();
  await page.unroute("**/api/bootstrap");
  await page.reload();
  await expect(bar).toBeHidden();
});

test("a new chat opens as a hero composer; a turn folds its work above a plain answer", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await expect(page.getByRole("heading", { name: /What should Fake do in alpha\?/ })).toBeVisible();
  await expect(page.getByText("It runs with its normal tools")).toBeVisible();
  await expect(page.getByTestId("tools-toggle")).toHaveCount(0);
  await sendAndWait(page, "hello tool **bold**");
  await expect(prompts(page)).toHaveText(["hello tool **bold**"]);
  await expect(answers(page).last().locator("strong", { hasText: "bold" })).toBeVisible();
  // One call is its own card: the row, with no "Used 1 tool" header over it.
  await expect(page.locator(".process-card").last()).toHaveClass(/is-single/);
  await expect(page.getByTestId("process-toggle")).toHaveCount(0);
  const row = page.getByTestId("tool-row").last();
  await expect(row).toHaveAttribute("data-tool", "read");
  await expect(row).toHaveAttribute("data-status", "done");
  await expect(row).toContainText("README.md");
  await row.getByRole("button").first().click();
  await expect(row.locator(".tool-card")).toContainText("# Fake README");
  await expect(page.getByTestId("thought-row").last()).toContainText("Thought");
  await expect(page.getByRole("button", { name: "Copy reply" }).last()).toBeVisible();
});

test("a lone tilde is an approximation: only two strike the text between them", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "growth of ~5% to ~10%, and ~~this part is gone~~");
  const answer = answers(page).last();
  await expect(answer).toContainText("~5% to ~10%");
  await expect(answer.locator("del")).toHaveCount(1);
  await expect(answer.locator("del")).toHaveText("this part is gone");
});

test("raw HTML in an answer reads as the text it is, not as an element", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // The fake echoes the prompt, so both the tag and the script arrive as answer text.
  await sendAndWait(page, "Hemis wrote <the thought> and <script>alert(1)</script> into the answer");
  const answer = answers(page).last();
  await expect(answer).toContainText("<the thought>");
  await expect(answer).toContainText("<script>alert(1)</script>");
  await expect(answer.locator("script")).toHaveCount(0);
});

test("an edit row carries its +N −M badge", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "please edit the app");
  await openFold(page);
  const row = page.getByTestId("tool-row").last();
  await expect(row).toHaveAttribute("data-tool", "edit");
  await expect(row.getByText("+1", { exact: true })).toBeVisible();
  await expect(row.getByText("−1", { exact: true })).toBeVisible();
  await row.getByRole("button").first().click();
  // Opened, it is the diff: the old line in red, the new in green.
  await expect(row.locator(".diff-line.is-del .diff-text")).toHaveText("a");
  await expect(row.locator(".diff-line.is-add .diff-text")).toHaveText("b");
});

test("a finished turn's counts show once, on its changed files card", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "please edit the app, then read a tool");
  const turn = page.getByTestId("turn").last();
  // A settled turn with files renders the changed files card, so the fold head repeats no diffstat.
  await expect(turn.getByTestId("process-toggle")).toHaveAttribute("aria-expanded", "false");
  await expect(turn.getByTestId("process-toggle").getByTestId("change-stat")).toHaveCount(0);
  // The card's head says how many files and how much, and the paths themselves are rows under it.
  const changed = turn.getByTestId("changed-files");
  await expect(changed).toContainText("Edited 1 file");
  await expect(changed.getByTestId("change-stat")).toHaveText("+1 −1");
  await expect(changed.getByRole("button", { name: "src/app.ts", exact: true })).toBeVisible();
  // Its Review button is the same way into the panel the chat header's is.
  await changed.getByRole("button", { name: "Review", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Review changes" })).toBeVisible();
});

test("a changed file outside the project keeps its icon and path on one line", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // The fake writes outside the workspace: the row's path is absolute, so it is no link. It still has to be a row -
  // one line, with the path starting where the card's own title starts.
  await sendAndWait(page, "save the report to my desktop");
  const changed = page.getByTestId("changed-files");
  await expect(changed).toContainText("Edited 1 file");
  await expect(changed.getByRole("button", { name: /pi-report\.md/ })).toHaveCount(0);
  const box = async (locator: ReturnType<typeof changed.locator>) => {
    const at = await locator.first().boundingBox();
    expect(at).not.toBeNull();
    return at as NonNullable<typeof at>;
  };
  const icon = await box(changed.locator(".changed-row .icon"));
  const path = await box(changed.locator(".changed-row code"));
  // One line: the path's box starts beside the icon's, not under it.
  expect(path.y).toBeLessThan(icon.y + icon.height);
  expect(path.y).toBeGreaterThan(icon.y - icon.height);
  // And it starts in the head's text column, not at the card's edge.
  const title = await box(changed.locator(".changed-title"));
  expect(Math.abs(path.x - title.x)).toBeLessThanOrEqual(1.5);
});

test("tool cards: the harness's numbered diff, a terminal, a search, a fetch", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "showcase");
  await openFold(page);
  const tool = (name: string) => page.locator(`[data-testid="tool-row"][data-tool="${name}"]`);
  for (const name of ["edit", "write", "bash", "grep", "web_fetch"]) await tool(name).getByRole("button").first().click();
  // Pi's own diff wins over the arguments': its line numbers, its skipped run, the changed words marked.
  const edit = tool("edit");
  const diff = edit.locator(".diff");
  expect(Number(await diff.getAttribute("aria-rowcount"))).toBeGreaterThan(0);
  expect(await diff.locator(".diff-line [role=cell]").count()).toBeGreaterThan(0);
  await expect(edit.locator(".diff-line.is-add .diff-no").first()).toHaveText("11");
  await expect(edit.locator(".diff-gap")).toHaveCount(1);
  await expect(edit.locator(".diff-line.is-add .diff-word").first()).toHaveText(", host");
  await expect(edit.locator(".drow-aside")).toHaveText("+3 −2");
  await expect(tool("write").locator(".diff-line.is-add")).toHaveCount(4);
  await expect(tool("write").locator(".drow-aside")).toHaveText("+4");
  await expect(tool("bash").locator(".term-command")).toHaveText("$npm test -- --run tool-diff");
  await expect(tool("bash").locator(".term-output")).toContainText("5 passed");
  await expect(tool("grep").locator(".tool-sentence")).toHaveText("Searched for listen\\( in src");
  await expect(tool("web_fetch").getByRole("link", { name: "https://example.com/docs/listen" })).toBeVisible();
  // Todos read as a checklist, never as JSON.
  // Adjacent plans fold onto the lowercase `todo_write` row; no duplicate uppercase plan card.
  await expect(tool("todo_write").locator(".tool-sentence")).toHaveText("Updated the plan");
  await tool("todo_write").getByRole("button").first().click();
  await expect(tool("todo_write").locator(".todo-card-row.is-done").first()).toHaveText("Normalize each harness's diff");
  await expect(tool("todo_write").locator(".todo-card-row.is-done").last()).toHaveText("Ship the diff view");
  await expect(tool("todo_write").locator(".tool-sentence")).toHaveText("Updated the plan");
  await expect(page.getByTestId("process-toggle").last()).toContainText("Used 8 tools");
});

test("an expanded thought shows its text once, not in the header and the body", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "hello thought");
  await openFold(page);
  const thought = page.getByTestId("thought-row").last();
  await expect(thought).toContainText("Considering: Echo: hello thought");
  await thought.getByRole("button").first().click();
  await expect(thought.locator(".thought-body")).toContainText("Considering: Echo: hello thought");
  // The header preview hides once open: the text appears exactly once.
  await expect(thought.getByText("Considering: Echo: hello thought", { exact: false })).toHaveCount(1);
});

test("switch harness without reloading; capabilities change the composer", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page, "Fake B");
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  await expect(page.getByTestId("permission-picker")).toHaveCount(0);
  // Waiting for the stop keeps this held until the caret's two real clicks have happened.
  await send(page, "halfdone interrupt");
  await expect(page.getByRole("button", { name: "Queue (follow-up)", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Steer now", exact: true })).toHaveCount(0);
  await page.getByRole("textbox", { name: "Message" }).fill("change of plan");
  await page.getByRole("button", { name: "More send actions" }).click();
  await page.getByRole("menuitem", { name: "Stop and send", exact: true }).click();
  await expect(answers(page).last()).toContainText("Echo: change of plan", { timeout: 15_000 });
  await expect(status(page)).toHaveText("Idle", { timeout: 15_000 });
  await chooseHarness(page, "Fake");
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
});

test("the harness menu lists every harness with its mark and accent and works from the keyboard", async ({ page }) => {
  await signInAndOpen(page);
  await showSidebar(page);
  const row = page.getByRole("complementary", { name: "Sessions" }).getByRole("button", { name: /^Harness: / });
  await expect(row).toContainText("Fake");
  await row.focus();
  await page.keyboard.press("ArrowDown");
  const menu = page.getByRole("listbox", { name: "Harness" });
  await expect(menu).toBeFocused();
  await expect(menu.getByRole("option", { name: "Fake", exact: true })).toHaveAttribute("aria-selected", "true");
  // Each mark is coloured from the server's accent. Unknown/custom harnesses keep a
  // neutral connection glyph, still beside their name, not a missing image.
  const marks = menu.locator(".harness-mark");
  // The e2e server offers Fake, Fake B and OpenCode (a stand-in), each with a mark.
  await expect(marks).toHaveCount(3);
  await expect(marks.first()).toHaveClass(/is-fallback/);
  // The fallback glyph is drawn in currentColor with no tile behind it, so the accent is its text colour.
  const colours = await marks.evaluateAll((els) => els.map((el) => getComputedStyle(el).color));
  expect(new Set(colours).size).toBe(3);
  // (OpenCode has a real mark with its own tile; only the fallback glyphs are bare.)
  const tiles = await marks.evaluateAll((els) => els.filter((el) => el.classList.contains("is-fallback")).map((el) => getComputedStyle(el).backgroundColor));
  expect(tiles.every((c) => c === "rgba(0, 0, 0, 0)")).toBe(true);
  const descriptors = await marks.evaluateAll((els) => els.map((el) => ({ label: el.getAttribute("aria-label"), hidden: el.getAttribute("aria-hidden") })));
  expect(descriptors.every((d) => d.hidden === "true" && !d.label)).toBe(true);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(menu).toHaveCount(0);
  await expect(row).toContainText("Fake B");
  await expect(row).toBeFocused();
  // Escape closes without changing anything.
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(row).toContainText("Fake B");
});

test("steer and follow-up while running, shown in the status stack", async ({ page }) => {
  test.setTimeout(60_000);
  await signInAndOpen(page);
  await newChat(page);
  // Twice the usual run: every step below up to the steer's row happens while it goes.
  await send(page, "slow and long");
  // The start screen is held, inert, until the chat draws; words typed before then are dropped, so wait for the chat.
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  const box = page.getByRole("textbox", { name: "Message" });
  await box.fill("then summarize");
  const primary = page.getByRole("button", { name: "Steer now", exact: true });
  await expect(primary).toBeVisible();
  const geometry = await primary.evaluate((el) => {
    const parent = el.getBoundingClientRect();
    const icon = el.querySelector("svg")!.getBoundingClientRect();
    const text = el.querySelector("span")!.getBoundingClientRect();
    return { height: parent.height, gap: text.left - icon.right, textHeight: text.height, parentHeight: parent.height };
  });
  expect(Math.abs(geometry.height - 32)).toBeLessThanOrEqual(0.02);
  expect(geometry.textHeight).toBeLessThanOrEqual(geometry.parentHeight);
  expect(geometry.gap).toBeGreaterThanOrEqual(6);
  await page.getByRole("button", { name: "More send actions" }).click();
  await expect(page.getByRole("menuitem", { name: "Steer now", exact: true })).toHaveText("Steer nowDefault");
  await expect(page.getByRole("menuitem", { name: "Then…", exact: true })).not.toContainText("Ctrl+Shift+Enter");
  await page.getByRole("menuitem", { name: "Then…", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: "Then, after the run" })).toContainText("Ctrl+Shift+Enter");
  const targets = page.getByRole("menu", { name: "Then hand off to" }).getByRole("menuitem", { name: "Fake B" });
  await expect(targets).toContainText("With this message");
  const noteBoxes = await targets.evaluate((el) => [...el.querySelectorAll("span")].map((span) => span.getBoundingClientRect()).filter((box) => box.width > 0 && box.height > 0));
  expect(noteBoxes).toHaveLength(2);
  expect(noteBoxes[0]!.x + noteBoxes[0]!.width).toBeLessThan(noteBoxes[1]!.x);
  expect(noteBoxes[1]!.x - (noteBoxes[0]!.x + noteBoxes[0]!.width)).toBeGreaterThanOrEqual(12);
  await page.getByRole("menuitem", { name: "Then…", exact: true }).click();
  await page.getByRole("menuitem", { name: "Queue (follow-up)", exact: true }).click();
  await openIsland(page, "Queue");
  await expect(page.getByTestId("queue-row").filter({ hasText: "then summarize" })).toContainText("Queue (follow-up)");
  await box.fill("focus on tests");
  await page.getByRole("button", { name: "Steer now", exact: true }).click();
  await openIsland(page, "Queue");
  const steering = page.getByTestId("queue-row").filter({ hasText: "focus on tests" });
  await expect(steering).toContainText("Steer now");
  expect((await steering.boundingBox())!.y).toBeLessThan((await box.boundingBox())!.y);
  await expect(prompts(page)).toHaveText(["slow and long"]);
  await expect(status(page)).toHaveText("Idle", { timeout: 30_000 });
  // The steer is an ordinary bubble, in the order it reached the agent.
  await expect(prompts(page)).toHaveText(["slow and long", "focus on tests", "then summarize"]);
  await expect(page.getByTestId("queue-row")).toHaveCount(0);
});

test("stop shows Stopping, then settles with the turn marked stopped", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow and long");
  await expect(status(page)).toHaveText("Working");
  const stop = page.getByRole("button", { name: "Stop the agent" });
  const restWash = await stop.evaluate((el) => getComputedStyle(el).backgroundColor);
  await stop.hover();
  // The wash eases in: read it once it has started to change and its transitions are over, not on the frame the pointer lands.
  await expect(stop).not.toHaveCSS("background-color", restWash);
  const hovered = await stop.evaluate(async (el) => {
    await Promise.all(el.getAnimations().map((a) => a.finished.catch(() => undefined)));
    return { bg: getComputedStyle(el).backgroundColor, edge: getComputedStyle(el).borderTopColor };
  });
  const rgb = (value: string) => (value.match(/[\d.]+/g) ?? []).slice(0, 3).map(Number);
  // The neutral round-button hover must not erase the danger wash: both fill and edge stay red-dominant.
  expect(hovered.bg).not.toBe(restWash);
  for (const colour of [hovered.bg, hovered.edge]) {
    const channels = rgb(colour);
    expect(channels).toHaveLength(3);
    const [r, g, b] = channels as [number, number, number];
    expect(r - g).toBeGreaterThan(0.1);
    expect(r - b).toBeGreaterThan(0.1);
  }
  await stop.click();
  await expect(status(page)).toHaveText(/Stopping|Idle/);
  await expect(status(page)).toHaveText("Idle", { timeout: 15_000 });
  await expect(page.locator(".stopped-pill")).toHaveText("Stopped");
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeVisible();
});

test("coarse composer actions keep finger-sized targets and a centered chevron", async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, deviceScaleFactor: 1 });
  const page = await context.newPage();
  try {
    await signInAndOpen(page);
    await newChat(page);
    await send(page, "slow and long");
    await expect(status(page)).toHaveText("Working");
    // The composer itself names the run, not only the header and sidebar.
    await expect(page.locator(".composer-input")).toHaveAttribute("data-placeholder", /^Working · /);
    // The context chip is a thumb target, and attachment steps aside instead of a stranded + row.
    const ring = await page.locator(".context-ring").boundingBox();
    expect(ring).not.toBeNull();
    expect(ring!.width).toBeGreaterThanOrEqual(44);
    expect(ring!.height).toBeGreaterThanOrEqual(44);
    await expect(page.locator(".composer-attach")).toBeHidden();
    const stop = page.getByRole("button", { name: "Stop the agent" });
    const stopBox = await stop.boundingBox();
    expect(stopBox).not.toBeNull();
    expect(stopBox!.width).toBeGreaterThanOrEqual(44);
    expect(stopBox!.height).toBeGreaterThanOrEqual(44);
    const actions = page.locator(".composer-actions .pill-btn");
    await expect(actions.first()).toBeVisible();
    for (const box of await actions.evaluateAll((els) => els.map((el) => el.getBoundingClientRect().toJSON()))) {
      expect(box.height).toBeGreaterThanOrEqual(44);
    }
    // Five coarse actions share one row: no wrapped label and no sideways overflow.
    expect(await actions.evaluateAll((els) => els.every((el) => getComputedStyle(el).whiteSpace === "nowrap"))).toBe(true);
    expect(await page.locator(".composer-actions").evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
      await page.locator(".composer-actions").evaluate((el) => el.clientWidth),
    );
    const more = page.locator(".then-split .then-more");
    const bounds = await more.boundingBox();
    expect(bounds).not.toBeNull();
    expect(bounds!.width).toBeGreaterThanOrEqual(44);
    expect(bounds!.height).toBeGreaterThanOrEqual(44);
    const offCentre = await more.evaluate((el) => {
      const button = el.getBoundingClientRect();
      const chevron = el.querySelector("svg")!.getBoundingClientRect();
      return Math.abs((chevron.left + chevron.width / 2) - (button.left + button.width / 2));
    });
    expect(offCentre).toBeLessThanOrEqual(1.1);
    await stop.click();
    await expect(status(page)).toHaveText("Idle", { timeout: 15_000 });
    const sendButton = page.getByRole("button", { name: "Send", exact: true });
    await expect(sendButton).toBeVisible();
    // Check the CSS-pixel hit area, not the floating-point projection of its viewport coordinates.
    const sendBox = await sendButton.evaluate((el) => {
      const style = getComputedStyle(el);
      return { width: parseFloat(style.width), height: parseFloat(style.height) };
    });
    expect(sendBox.width).toBeGreaterThanOrEqual(44);
    expect(sendBox.height).toBeGreaterThanOrEqual(44);
    await expect(page.locator(".composer-attach")).toBeVisible();
    const idleRing = await page.locator(".context-ring").boundingBox();
    expect(idleRing).not.toBeNull();
    // A box is the projection of a scaled layout, so 44 px can read 43.99998.
    expect(idleRing!.width).toBeGreaterThan(43.99);
    expect(idleRing!.height).toBeGreaterThan(43.99);
  } finally {
    await context.close();
  }
});

test("an approval takes over the composer and is recorded in the turn", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask before reading");
  const card = page.getByTestId("approval-card");
  await expect(card).toContainText("Waiting for approval");
  await expect(card).toContainText("Allow tool: read");
  await expect(page.getByRole("textbox", { name: "Message" })).toHaveCount(0);
  // Stop, the optional note's word, then the two decisions.
  await expect(card.getByRole("button")).toHaveText(["Stop", "Add reason…", "Deny", "Approve"]);
  await expect(page.locator(".composer-card")).toHaveCount(0);
  await expect(card.getByRole("button", { name: "Approve" })).toHaveCSS("font-weight", "650");
  await card.getByRole("button", { name: "Add reason…" }).click();
  await expect(card.getByLabel("Reason for denial (optional)")).toBeVisible();
  await expect(card.getByLabel("Reason for denial (optional)")).toHaveCSS("min-height", "32px");
  await expect(card.getByRole("button", { name: "Add reason…" })).toHaveCount(0);
  await card.getByRole("button", { name: "Approve" }).click();
  await expect(card).toHaveCount(0);
  await expect(status(page)).toHaveText("Idle", { timeout: 15_000 });
  await openFold(page);
  await expect(page.getByTestId("request-row")).toContainText("Approved");
  await expect(page.locator('[data-testid="tool-row"][data-status="done"]')).toHaveCount(1);
});

test("a sudo prompt is a password field and the value is not kept", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "sudo please");
  const card = page.getByTestId("approval-card");
  await expect(card).toContainText("Waiting for your answer");
  await expect(card).toContainText("Sudo password");
  const field = card.getByLabel("Sudo password");
  await expect(field).toHaveAttribute("type", "password");
  await field.fill("hunter2");
  await card.getByRole("button", { name: "Submit" }).click();
  await expect(card).toHaveCount(0);
  await expect(status(page)).toHaveText("Idle", { timeout: 15_000 });
  await openFold(page);
  await expect(page.getByTestId("request-row")).toContainText("Answered");
  await expect(page.getByTestId("answer").last()).toContainText("Password accepted");
  await expect(page.locator("body")).not.toContainText("hunter2");
});

test("a question lists its options as numbered rows, and a number picks one", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "quiz please");
  const card = page.getByTestId("approval-card");
  await expect(card).toContainText("Waiting for your answer");
  await expect(card.locator(".approval-chip")).toHaveText("1 of 2");
  await expect(card.locator(".approval-headline")).toHaveText("Move both theme AND text size into config.yml?");
  await expect(card.locator(".choice-label")).toHaveText(["Both sharedRecommended", "Only text size shared, theme stays per-device", "Other (type your own)"]);
  await expect(card.locator(".choice.is-recommended")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("2");
  await expect(card).toHaveCount(0);
  await expect(page.getByTestId("answer").last()).toContainText("Chose: Only text size shared, theme stays per-device");

  await send(page, "quiz described");
  await expect(card.locator(".approval-chip")).toHaveText("Settings");
  await expect(card.locator(".approval-headline")).toHaveText("Should the theme and the text size both move into config.yml?");
  await expect(card.locator(".choice-detail")).toHaveText(["Every device gets the same look.", "The theme stays per device.", "Keep both in each browser."]);
  await card.getByRole("button", { name: "Dismiss" }).click();
  await expect(card).toHaveCount(0);
});

test("a prompt's actions show on hover: edit replaces it in place, retry branches where the harness cannot", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first idea");
  await sendAndWait(page, "second idea");
  const second = page.locator(".turn-prompt").nth(1);
  const actions = second.getByTestId("prompt-actions");
  await expect(page.locator(".turn-prompt").nth(0).getByTestId("prompt-actions")).toHaveCSS("opacity", "0");
  await second.hover();
  await expect(actions).toHaveCSS("opacity", "1");
  await actions.getByRole("button", { name: "Edit" }).click();
  const editor = page.getByRole("textbox", { name: "Edit message" });
  await expect(editor).toHaveValue("second idea");
  await expect(page.locator(".prompt-editor-note")).toHaveText("Replaces this message and everything after it");
  await editor.fill("a better second idea");
  await page.keyboard.press("Control+Enter");
  await expect(page.getByTestId("user-prompt")).toHaveText(["first idea", "a better second idea"]);
  await expect(page.getByTestId("answer").last()).toContainText("Echo: a better second idea", { timeout: 15_000 });
  await expect(page.getByTestId("turn")).toHaveCount(2);

  // Fake B cannot replace a message: Retry runs it again in a branch, and the original stays.
  await newChat(page, "Fake B");
  await sendAndWait(page, "only question");
  const first = page.locator(".turn-prompt").first();
  await first.hover();
  await first.getByRole("button", { name: "Retry" }).click();
  await expect(page.locator(".banner")).toContainText("Branched from before message 1");
  await expect(page.getByTestId("answer").last()).toContainText("Echo: only question", { timeout: 15_000 });
});

test("hovering a turn shows when it was sent and how fast it went", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "when was this");
  // A settled turn's card shuts on its spring: let it land, so the rows below are measured at rest.
  await expect(page.getByTestId("turn").last().locator(".collapse")).toHaveCount(0);
  const turn = page.getByTestId("turn").last();
  // The prompt's time sits among its actions, with the full date on its title.
  const when = turn.locator(".prompt-time");
  await turn.getByTestId("user-prompt").hover();
  await expect(turn.getByTestId("prompt-actions")).toHaveCSS("opacity", "1");
  await expect(when).toHaveText(/\d{1,2}:\d{2}/);
  await expect(when).toHaveAttribute("title", /\d/);
  // The answer's row says when it was written and how long the turn took, only once the answer is hovered or focused.
  const timing = turn.getByTestId("answer-timing");
  await expect(timing).toHaveText(/\d+(\.\d+)?s/);
  await expect(turn.locator(".answer-time")).toHaveText(/\d{1,2}:\d{2}/);
  await expect(turn.locator(".answer-time")).toHaveAttribute("title", /\d/);
  const row = turn.locator(".answer-actions");
  await expect(row).toHaveCSS("opacity", "0");
  const before = await row.boundingBox();
  await turn.getByTestId("answer").hover();
  await expect(row).toHaveCSS("opacity", "1");
  // Hovering fades the row in; the row itself must not move (within a pixel: sub-pixel rounding is noise).
  const after = await row.boundingBox();
  for (const edge of ["x", "y", "width", "height"] as const) expect(Math.abs(after![edge] - before![edge])).toBeLessThan(1);
  // Keyboard focus in the row shows it too.
  await page.mouse.move(0, 0);
  await expect(row).toHaveCSS("opacity", "0");
  await turn.getByRole("button", { name: "Copy reply" }).focus();
  await page.keyboard.press("Tab");
  await expect(row).toHaveCSS("opacity", "1");
});

test("a divider marks the turn where the model changed", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "on the first model");
  await sendAndWait(page, "still the first");
  await expect(page.getByTestId("model-switch")).toHaveCount(0);
  await page.getByTestId("model-picker").click();
  await page.getByRole("combobox", { name: "Search models" }).fill("slow");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("model-picker")).toHaveAccessibleName("Model: Fake Slow");
  await sendAndWait(page, "now on another");
  await expect(page.getByTestId("model-switch")).toHaveCount(1);
  await expect(page.getByTestId("model-switch")).toHaveText("Switched to Fake Slow");
  await expect(page.locator(".turn").nth(2).locator("xpath=preceding-sibling::*[1]")).toHaveAttribute("data-testid", "model-switch");
});

test("a folded live turn keeps its latest thought in view", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow stream please");
  await expect(page.getByTestId("process-toggle")).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByTestId("live-thought")).toHaveCount(0);
  // Not a mouse click: the header moves with every streamed line, and waiting for it to hold still can outlast the run.
  await page.getByTestId("process-toggle").press("Enter");
  await expect(page.getByTestId("live-thought")).toContainText("Considering: Echo: slow stream please");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await expect(page.getByTestId("live-thought")).toHaveCount(0);
});

test("a chip offers to compact a full context before the next message", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "a small start");
  await expect(page.getByTestId("compact-chip")).toHaveCount(0);
  await sendAndWait(page, "bloat it");
  const chip = page.getByTestId("compact-chip");
  await expect(chip).toHaveText(/^Full \d+k$/);
  await chip.click();
  await expect(chip).toHaveText(/^Compact \d+k$/);
  await expect(chip).toHaveAttribute("aria-pressed", "true");
  // The on-state is the warn tint, not a hover wash: pointing at it must not wipe the colour that says it.
  // The rule's own values come from a static probe (a fresh element is not mid-fade), the live chip from its
  // computed style once the pointer has rested on it past the hover fade.
  const styleOf = () => page.evaluate(() => {
    const probe = document.createElement("button");
    probe.className = "compact-chip is-on";
    const wash = document.createElement("div");
    wash.style.background = "var(--hover)";
    document.body.append(probe, wash);
    const on = { color: getComputedStyle(probe).color, background: getComputedStyle(probe).backgroundColor };
    const hoverWash = getComputedStyle(wash).backgroundColor;
    probe.remove();
    wash.remove();
    return { on, hoverWash };
  });
  const { on, hoverWash } = await styleOf();
  expect(hoverWash).not.toBe(on.background);
  await page.mouse.move(0, 0);
  await expect.poll(() => chip.evaluate((el) => getComputedStyle(el).color)).toBe(on.color);
  await chip.hover();
  await page.waitForTimeout(250);
  await expect.poll(() => chip.evaluate((el) => getComputedStyle(el).color)).toBe(on.color);
  expect(await chip.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toBe(hoverWash);
  await page.mouse.move(0, 0);
  await send(page, "now compact first");
  await expect(page.getByTestId("chat-status")).toHaveText("Compacting");
  await expect(page.getByTestId("answer").last()).toContainText("Echo: now compact first", { timeout: 20_000 });
  await expect(chip).toHaveCount(0);
});

test("compaction has a live row and a lasting boundary after it finishes", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "before compaction");
  // Held for seconds: the panel below is opened and read while the compaction still runs.
  await send(page, "/compact slow");
  await expect(page.getByTestId("compaction-live")).toHaveText("Compacting context…");
  await page.getByTestId("context-ring").click();
  const panel = page.getByRole("dialog", { name: "Context and usage" });
  await expect(panel.getByTestId("compacting-context")).toContainText("Compacting context…");
  await expect(panel.getByTestId("compacting-context")).toContainText("The current size stays until the harness reports the new one.");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  const marker = page.getByTestId("compaction-marker");
  await expect(marker).toContainText("Compacted conversation");
  await expect(marker).toContainText("The agent continued from a summary");
  await expect(marker.getByRole("button", { name: "Dismiss notice" })).toHaveCount(0);
  await expect(panel.getByTestId("compacting-context")).toHaveCount(0);
  // The divider is the only rule under the answer: nothing else draws a line right above it.
  await expect(marker).toHaveCSS("border-top-width", "1px");
  await expect(marker.locator("..")).toHaveCSS("border-top-width", "0px");
  await page.getByTestId("context-ring").click();
  await page.reload();
  await expect(page.getByTestId("compaction-marker")).toContainText("The agent continued from a summary");
  await expect(page.getByTestId("compaction-live")).toHaveCount(0);
});

test("a chat reopened after a mid-run compaction folds the calls it kept", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "midcompact toolchain");
  await expect(page.getByTestId("answer").last()).toContainText("Echo: midcompact toolchain");
  await page.getByRole("button", { name: "Chat actions" }).click();
  await page.getByRole("menuitem", { name: "Close chat" }).click();
  await page.locator(".session", { hasText: "midcompact toolchain" }).click();
  const marker = page.getByTestId("compaction-marker");
  await expect(marker).toContainText("Earlier conversation compacted");
  const fold = page.getByTestId("process-toggle");
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator(".process-body").getByRole("button")).toHaveCount(0);
  await expect(page.getByTestId("answer")).toBeVisible();
  const [above, below] = await Promise.all([marker.boundingBox(), fold.boundingBox()]);
  expect(above!.y + above!.height).toBeLessThanOrEqual(below!.y);
  await fold.click();
  await expect(fold).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator(".process-body").getByRole("button").first()).toBeVisible();
});

test("a chat reopened at a compaction shows what came before it, apart", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "tool before the cut");
  await send(page, "/compact");
  const marker = page.getByTestId("compaction-marker");
  await expect(marker).toContainText("Compacted conversation");
  // Its turns are still on the page, so there is nothing to show apart.
  await expect(marker.getByRole("button")).toHaveCount(0);
  await sendAndWait(page, "after the cut");
  await page.getByRole("button", { name: "Chat actions" }).click();
  await page.getByRole("menuitem", { name: "Close chat" }).click();
  await page.locator(".session", { hasText: "before the cut" }).click();
  await expect(marker).toContainText("Earlier conversation compacted");
  await expect(page.getByTestId("turn").filter({ hasText: "before the cut" })).toHaveCount(0);
  await marker.getByRole("button", { name: "Show earlier conversation" }).click();
  const sheet = page.getByRole("dialog", { name: "Earlier conversation" });
  await expect(sheet).toContainText("tool before the cut");
  await expect(sheet).toContainText("Echo: tool before the cut");
  await expect(sheet).not.toContainText("after the cut");
  await page.keyboard.press("Escape");
  await expect(sheet).toHaveCount(0);
  // Find reaches it too: counted beside the chat's own places, and opened on the newest one.
  await page.keyboard.press("Control+f");
  const word = page.getByRole("searchbox", { name: "Find in chat" });
  await word.fill("before the cut");
  await expect(page.getByTestId("find-count")).toHaveText("No matches");
  // By keyboard: the notice that the chat was closed can still lie over the bar. The thought, the prompt and the answer hold it.
  await page.getByRole("button", { name: "3 in the earlier conversation" }).press("Enter");
  await expect(sheet).toContainText("3 of 3");
  await sheet.getByRole("button", { name: "Previous match" }).click();
  await expect(sheet).toContainText("2 of 3");
  await sheet.getByRole("button", { name: "Close" }).click();
  await expect(sheet).toHaveCount(0);
  await word.fill("nowhere at all");
  await expect(page.getByRole("button", { name: "in the earlier conversation" })).toHaveCount(0);
});

test("a folded run keeps a mid-run compaction visible", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "midcompact please");
  await expect(page.getByTestId("compaction-live")).toHaveText("Compacting context…");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  const fold = page.getByTestId("process-toggle");
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await expect(fold.getByTestId("compact-fold")).toHaveText("Compacted");
  await fold.click();
  const marker = page.getByTestId("compaction-marker");
  await expect(marker).toContainText("Compacted conversation automatically");
  await expect(marker).toContainText("The agent continued from a summary");
  await fold.click();
  await expect(fold.getByTestId("compact-fold")).toHaveText("Compacted");
  await expect(page.getByTestId("answer").last()).toContainText("Echo: midcompact please");
  await sendAndWait(page, "another turn");
  await sendAndWait(page, "a third message");
  await expect(page.getByTestId("turn").first().getByTestId("compact-fold")).toHaveText("Compacted");
  await expect(page.getByTestId("turn").last().getByTestId("compact-fold")).toHaveCount(0);
});

test("selecting text in an answer offers to quote it into the message", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "something to quote");
  await page.getByTestId("answer").last().locator("p").first().evaluate((p) => {
    const range = document.createRange();
    range.selectNodeContents(p);
    const sel = window.getSelection();
    sel?.removeAllRanges();
    sel?.addRange(range);
  });
  await page.getByTestId("quote-btn").click();
  const box = page.getByRole("textbox", { name: "Message" });
  await expectDraft(box).toBe("> Echo: something to quote\n\n");
  await expect(box).toBeFocused();
  await page.keyboard.type("Why?");
  await page.keyboard.press("Enter");
  const bubble = page.getByTestId("user-prompt").last();
  await expect(bubble.locator(".bubble-quote")).toHaveText("Echo: something to quote");
  await expect(bubble.locator(".bubble-text")).toHaveText("Why?");
});

test("a one-line shell block in an answer runs in the project and its output can join the message", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await page.getByRole("textbox", { name: "Message" }).fill("try this:\n```bash\necho hello from $(basename \"$PWD\")\n```");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  const block = page.getByTestId("answer").last().locator(".code-block");
  await expect(block).toHaveCount(1, { timeout: 15_000 });
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await block.hover();
  await block.getByRole("button", { name: "Run" }).click();
  const out = page.getByTestId("run-output");
  await expect(out.locator(".run-text")).toHaveText("hello from alpha");
  await expect(out.locator(".run-meta")).toContainText("exit 0");
  // A delegated run's brief also uses .run-output, but it must not turn this independent output
  // card into a padded nested answer; assert the computed reference rather than only the card's presence.
  await expect(out).toHaveCSS("max-height", "none");
  await expect(out).toHaveCSS("padding-left", "0px");
  await expect(out).toHaveCSS("border-top-width", "1px");
  await expect(out).toHaveCSS("border-left-width", "2px");
  const head = out.locator(".run-head");
  await expect(head).toHaveCSS("width", await out.evaluate((el) => `${el.clientWidth}px`));
  await expect(head).toHaveCSS("padding-left", "10px");
  await expect(head).toHaveCSS("border-bottom-width", "1px");
  await expect(out.locator(".run-cmd")).toHaveCSS("border-width", "0px");
  await out.getByRole("button", { name: "Add to message" }).click();
  await expectDraft(page.getByRole("textbox", { name: "Message" })).toMatch(/^```\n\$ echo hello from .*\nhello from alpha\n```\n\(exit 0\)\n\n$/);
});

test("a code block in an answer has a header with its language (none without one), line numbers on a long block, and a Wrap toggle", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await signInAndOpen(page);
  await newChat(page);
  const long = Array.from({ length: 8 }, (_, i) => `const v${i + 1} = ${i + 1};`).join("\n");
  await send(page, `blocks:\n\`\`\`typescript\n${long}\n\`\`\`\n\n\`\`\`\nplain one\nplain two\n\`\`\``);
  const blocks = page.getByTestId("answer").last().locator(".code-block");
  await expect(blocks).toHaveCount(2, { timeout: 15_000 });
  await expect(status(page)).toHaveText("Idle", { timeout: 20_000 });
  const [typed, plain] = [blocks.nth(0), blocks.nth(1)];
  await expect(typed.locator(".code-lang")).toHaveText("TypeScript");
  await expect(plain.locator(".code-lang")).toHaveCount(0);
  // With no language there is no blank header band: the code starts at the block's top, and Copy floats over its corner.
  // Both tops in one read: the answer is still settling into place, and two reads a frame apart would differ by its drift.
  const gap = await plain.evaluate((el) => Math.abs(el.getBoundingClientRect().top - (el.querySelector("pre") as HTMLElement).getBoundingClientRect().top));
  expect(gap).toBeLessThan(1);
  await plain.hover();
  await expect(plain.getByRole("button", { name: "Copy code" })).toBeVisible();
  // Eight lines get a gutter drawn by CSS (so it is never copied); two do not, and a keyword is coloured.
  await expect(typed.locator("pre")).toHaveClass(/has-numbers/);
  await expect(typed.locator(".cl")).toHaveCount(8);
  expect(await typed.locator(".cl").nth(2).evaluate((el) => getComputedStyle(el, "::before").content)).toBe("counter(line)");
  await expect(typed.locator(".tk-keyword").first()).toHaveText("const");
  await expect(plain.locator("pre")).not.toHaveClass(/has-numbers/);
  // Wrap is one choice for every block, kept in the browser.
  const wrap = typed.getByRole("button", { name: "Wrap" });
  await expect(wrap).toHaveAttribute("aria-pressed", "false");
  await expect(typed).not.toHaveClass(/is-wrapped/);
  await typed.hover();
  await wrap.click();
  await expect(wrap).toHaveAttribute("aria-pressed", "true");
  await expect(typed).toHaveClass(/is-wrapped/);
  await expect(plain).toHaveClass(/is-wrapped/);
  expect(await page.evaluate(() => window.localStorage.getItem("awui.codeWrap"))).toBe("true");
  // The header actions are icon-only ghosts by name: no visible words, and Copy swaps to its check.
  await expect(wrap).toHaveText("");
  const copy = typed.getByRole("button", { name: "Copy code" });
  await expect(copy).toHaveText("");
  await typed.hover();
  await copy.click();
  await expect(typed.getByRole("button", { name: "Copied" })).toBeVisible();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toContain("const v1 = 1;");
  // The same block as a picture: the card with room around it, twice its size, in the keyword's own ink.
  // By its title, which stays: the text copy beside it can still be saying "Copied" too.
  const asImage = typed.getByTitle("Copy as image");
  await asImage.click();
  await expect(asImage).toHaveAccessibleName("Copied");
  // The text copy's own check may still be showing: the picture is there once the clipboard holds one.
  await expect.poll(() => page.evaluate(async () => (await navigator.clipboard.read())[0]?.types ?? [])).toContain("image/png");
  const picture = await page.evaluate(async () => {
    const [item] = await navigator.clipboard.read();
    const bitmap = await createImageBitmap(await (item as ClipboardItem).getType("image/png"));
    const canvas = Object.assign(document.createElement("canvas"), { width: bitmap.width, height: bitmap.height });
    const ctx = canvas.getContext("2d")!;
    ctx.drawImage(bitmap, 0, 0);
    const inks = new Set<string>();
    const data = ctx.getImageData(0, 0, bitmap.width, bitmap.height).data;
    for (let i = 0; i < data.length; i += 4) inks.add(`${data[i]},${data[i + 1]},${data[i + 2]}`);
    return { width: bitmap.width, height: bitmap.height, inks: inks.size, png: canvas.toDataURL() };
  });
  expect(picture.width).toBe((320 + 28 + 80) * 2);
  expect(picture.height).toBeGreaterThan(8 * 16 * 2);
  expect(picture.inks).toBeGreaterThan(20);
  if (process.env.AWUI_SCREENSHOTS) fs.writeFileSync(path.join(process.env.AWUI_SCREENSHOTS, "code-picture.png"), Buffer.from(picture.png.split(",")[1]!, "base64"));
  await wrap.click();
  await expect(typed).not.toHaveClass(/is-wrapped/);
});

test("reconnects after going offline without duplicating messages", async ({ page, context }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow stream");
  await expect(status(page)).toHaveText("Working");
  await context.setOffline(true);
  // With the status bar off, a dropped stream is the header's own word: the run cannot be true offline.
  await expect(status(page)).toHaveText("Offline");
  await expect(page.locator(".conn-banner")).toBeVisible();
  await page.waitForTimeout(800);
  await context.setOffline(false);
  await expect(status(page)).toHaveText("Idle", { timeout: 20_000 });
  await expect(prompts(page)).toHaveCount(1);
  await expect(answers(page)).toHaveCount(1);
  const text = await answers(page).first().innerText();
  expect(text.match(/Echo: slow stream/g)).toHaveLength(1);
});

test("a run keeps going after the browser closes, and another device can watch it finish", async ({ browser }) => {
  const laptop = await browser.newContext();
  const page = await laptop.newPage();
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow background run");
  await expect(status(page)).toHaveText("Working");
  // The browser goes away mid-run.
  await laptop.close();

  const phone = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const mobile = await phone.newPage();
  await signInAndOpen(mobile);
  await showSidebar(mobile);
  await mobile.locator(".session", { hasText: "slow background run" }).first().click();
  await expect(prompts(mobile)).toHaveText(["slow background run"]);
  // It ran to the end on its own: the whole answer, not a "Stopped" one.
  await expect(answers(mobile).last()).toContainText("line 60", { timeout: 20_000 });
  await expect(status(mobile)).toHaveText("Idle", { timeout: 20_000 });
  await expect(mobile.getByText("Stopped")).toHaveCount(0);
  await phone.close();
});

test("reload re-attaches, and the session list resumes the same live chat", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "remember me");
  const url = page.url();
  await page.reload();
  expect(page.url()).toBe(url);
  await expect(prompts(page)).toHaveText(["remember me"]);
  const row = page.locator(".session", { hasText: "remember me" });
  await expect(row).toBeVisible();
  // A live chat is the server's own detail, not a dot in the list: its row is not working and carries no
  // other run's mark.
  await expect(row.getByRole("img", { name: "Working" })).toHaveCount(0);
  await row.click();
  await expect(prompts(page)).toHaveText(["remember me"]);
  await page.getByRole("button", { name: "Chat actions" }).click();
  await page.getByRole("menuitem", { name: "Close chat" }).click();
  await expect(page.getByRole("heading", { name: "alpha", level: 2 })).toBeVisible();
  await page.locator(".session", { hasText: "remember me" }).click();
  await expect(prompts(page)).toHaveText(["remember me"]);
  await expect(answers(page)).toContainText("Echo: remember me");
});

test("model and thinking changes apply while idle", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("model-picker").click();
  await page.getByRole("combobox", { name: "Search models" }).fill("slow");
  await expect(page.getByRole("dialog", { name: "Choose a model" }).getByRole("option")).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("model-picker")).toHaveAccessibleName("Model: Fake Slow");
  // The effort slider: End goes to the strongest level, which applies once the knob settles.
  await page.getByTestId("thinking-picker").click();
  const effort = page.getByRole("slider", { name: "Thinking" });
  await expect(effort).toBeFocused();
  await page.keyboard.press("End");
  await expect(effort).toHaveAttribute("aria-valuetext", "High");
  await expect(page.getByTestId("thinking-picker")).toHaveAccessibleName("Thinking: high");
  await page.keyboard.press("Escape");
  await page.reload();
  await expect(page.getByTestId("model-picker")).toHaveAccessibleName("Model: Fake Slow");
  await expect(page.getByTestId("thinking-picker")).toHaveAccessibleName("Thinking: high");
  // No status bar: the header names the project and the run, and neither claims a connection it lacks.
  await expect(page.locator(".chat-header")).toContainText("alpha");
  await expect(page.getByTestId("chat-status")).toHaveText(/Idle|Working/);
  // A click on the track jumps to the nearest stop: the weakest, at its left end.
  await page.getByTestId("thinking-picker").click();
  // The panel unfurls from its chip on a spring: measure the track once it has landed.
  await page.getByRole("dialog", { name: "Thinking effort" }).evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  const track = page.locator(".effort-track");
  const box = (await track.boundingBox()) as { x: number; y: number; width: number; height: number };
  await page.mouse.click(box.x + 4, box.y + box.height / 2);
  await expect(page.getByRole("slider", { name: "Thinking" })).toHaveAttribute("aria-valuetext", "Off");
  await expect(page.getByTestId("thinking-picker")).toHaveAccessibleName("Thinking: off");
});

test("the permission mode changes mid-run, from its picker, by keyboard, and from the palette", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const picker = page.getByTestId("permission-picker");
  await expect(picker).toHaveAccessibleName("Permissions: Ask first");
  // Even the default mode is the full pill, as on every harness: the shield, the mode's word, and the chevron.
  const shield = picker.locator("svg.icon").first();
  await expect(shield).toBeVisible();
  expect((await shield.boundingBox())?.width ?? 0).toBeGreaterThan(0);
  await expect(picker.getByText("Ask first")).toBeVisible();
  // While a run goes the model and thinking wait for it; the permission mode does not.
  await send(page, "slow permissions");
  await expect(status(page)).toHaveText("Working");
  await expect(page.getByTestId("model-picker")).toBeDisabled();
  await picker.click();
  const list = page.getByRole("listbox", { name: "Permission mode" });
  await expect(list.getByRole("option")).toHaveText([/Ask first/, /Accept edits/, /Bypass/]);
  // The menu opens straight above its own pill (not above the whole composer card, with a gap between).
  await list.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  const pillBox = (await picker.boundingBox()) as { y: number };
  const listBox = (await list.boundingBox()) as { y: number; height: number };
  expect(pillBox.y - (listBox.y + listBox.height)).toBeLessThan(16);
  await list.getByRole("option", { name: "Accept edits" }).click();
  await expect(list).toBeHidden();
  await expect(picker).toHaveAccessibleName("Permissions: Accept edits");
  await expect(picker).toBeFocused();
  await expect(status(page)).toHaveText("Working");
  // By keyboard: ↓ opens the list on the current mode, End and Enter pick the last.
  await page.keyboard.press("ArrowDown");
  await expect(list).toBeFocused();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await expect(picker).toHaveAccessibleName("Permissions: Bypass");
  await expect(status(page)).toHaveText("Idle", { timeout: 20_000 });
  // A reload (or another device) shows the mode the harness is in.
  await page.reload();
  await expect(picker).toHaveAccessibleName("Permissions: Bypass");
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("permissions ask");
  await page.keyboard.press("Enter");
  await expect(picker).toHaveAccessibleName("Permissions: Ask first");
});

test("the model picker searches across providers, remembers recents, and works by keyboard", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const picker = page.getByTestId("model-picker");
  await picker.click();
  const dialog = page.getByRole("dialog", { name: "Choose a model" });
  const groups = dialog.getByRole("listbox", { name: "Models" }).getByRole("group");
  await expect(dialog).toContainText("Current Fake Echo");
  const search = page.getByRole("combobox", { name: "Search models" });
  await expect(search).toBeFocused();
  await page.getByRole("button", { name: "Refresh models" }).click();
  await expect(dialog.getByRole("option", { name: /Fake Fresh/ })).toBeVisible();
  await expect(dialog.getByRole("option", { name: /Fake Echo/ }).locator(".model-tag")).toHaveText("Reasoning up to High");
  // Grouped by provider, the current provider first.
  await expect(groups).toHaveCount(3);
  await expect(groups.first()).toHaveAccessibleName("fake");
  // Punctuation-insensitive: "gpt55" finds GPT-5.5 and GPT-5.5 Mini.
  await search.fill("gpt55");
  await expect(dialog.getByRole("option")).toHaveText([/GPT-5\.5/, /GPT-5\.5 Mini/]);
  await expect(dialog.getByRole("option").first().locator(".model-tag")).toHaveText("Reasoning up to Extra high");
  await page.keyboard.press("ArrowDown");
  const nextId = await dialog.getByRole("option", { name: "GPT-5.5 Mini", exact: true }).getAttribute("id");
  await expect(search).toHaveAttribute("aria-activedescendant", nextId!);
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(picker).toHaveAccessibleName("Model: GPT-5.5 Mini");
  await expect(picker).toBeFocused();
  // Recently used models show first next time (excluding the current one).
  await picker.click();
  await search.fill("glm flash");
  await page.keyboard.press("Enter");
  await expect(picker).toHaveAccessibleName("Model: GLM-5.3-Flash");
  await picker.click();
  await expect(groups.first()).toHaveAccessibleName("Recent");
  await expect(groups.first().getByRole("option")).toHaveText([/GPT-5\.5 Mini/]);
  await search.fill("zzz");
  await expect(dialog).toContainText("No models match “zzz”");
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  // Clicking outside closes it too.
  await picker.click();
  await page.locator(".chat-header").click({ position: { x: 20, y: 20 } });
  await expect(dialog).toBeHidden();
});

test("the model picker opens as a bottom sheet on phones", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await openChat(page);
  // A phone folds the composer's pickers into one chip; the model lives in its sheet.
  // The card rests folded to one row while idle, so the box takes focus first.
  await page.getByRole("textbox", { name: "Message" }).click();
  await page.getByTestId("config-chip").click();
  await page.getByRole("dialog", { name: "Chat settings" }).getByTestId("model-picker").click();
  const dialog = page.getByRole("dialog", { name: "Choose a model" });
  await expect(dialog).toBeInViewport();
  await expect(dialog).toHaveAttribute("data-morph", "");
  // Its place at rest: the morph is still growing it from the chip when the attribute lands.
  await expect(async () => {
    const box = (await dialog.boundingBox()) as { x: number; y: number; width: number; height: number };
    expect(box.x).toBeLessThanOrEqual(9);
    expect(box.x + box.width).toBeGreaterThanOrEqual(381);
  }).toPass({ timeout: 5_000 });
  await dialog.getByRole("option", { name: /GLM-5\.3-Flash/ }).click();
  await expect(page.getByTestId("config-chip")).toContainText("GLM-5.3-Flash");
});

test("raw pasted URLs in a user prompt become proper external links", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  const target = "https://huggingface.co/ISTA-DASLab/Inkling-2-Mini-GSQ-RCO-GGUF/tree/main";
  const prompt = `Hmm do you think if this is a better idea over the other inkling 2 mini ${target}`;
  await sendAndWait(page, prompt);
  const link = page.getByTestId("user-prompt").last().getByRole("link", { name: target });
  await expect(link).toHaveAttribute("href", target);
  await expect(link).toHaveAttribute("target", "_blank");
  await expect(link).toHaveAttribute("rel", "noopener noreferrer nofollow");
  await expect(page.getByTestId("user-prompt").last()).toHaveText(prompt);
});

test("markdown never renders raw HTML or unsafe links", async ({ page }) => {


  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, 'x [bad](javascript:alert(1)) [ok](https://example.com) <img src=x onerror="window.pwned=1"> ![pic](https://example.com/p.png)');
  const md = answers(page).last().locator(".md");
  await expect(md.locator("a", { hasText: "ok" })).toHaveAttribute("href", "https://example.com");
  await expect(md.locator("a", { hasText: "bad" })).toHaveCount(0);
  await expect(md.locator("img")).toHaveCount(0);
  await expect(md.locator(".md-image")).toHaveText("[image: pic]");
  expect(await page.evaluate(() => (window as unknown as { pwned?: number }).pwned)).toBeUndefined();
});

test("a reply written before a tool call shows as a reply, in order, with only the work folded", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "interleaved please");
  const turn = page.getByTestId("turn").last();
  const reply = turn.getByTestId("interim-reply");
  await expect(reply).toContainText("this is reply block 1");
  // The reply stays in view, above the card holding the command (one call, so the card is its row), and the answer comes after.
  const fold = turn.locator(".process-card");
  await expect(fold.last()).toContainText("Ran sleep 1");
  const top = async (l: ReturnType<typeof page.locator>) => (await l.boundingBox())?.y ?? 0;
  expect(await top(reply)).toBeLessThan(await top(fold.last()));
  expect(await top(fold.last())).toBeLessThan(await top(turn.getByTestId("answer")));
  await expect(turn.getByTestId("answer")).toContainText("Echo: interleaved please");
});

test("work the agent runs after its answer keeps its place below the reply", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "do it afterreply please");
  const turn = page.getByTestId("turn").last();
  const answer = turn.getByTestId("answer");
  await expect(answer).toContainText("The answer comes first");
  // The command that ran after the reply is a fold below it, not above.
  const after = turn.getByTestId("work-after");
  await expect(after).toBeVisible();
  await expect(after.getByTestId("tool-row")).toContainText("npm run lint");
  const top = (l: ReturnType<typeof page.locator>) => l.boundingBox().then((b) => b?.y ?? 0);
  expect(await top(after)).toBeGreaterThan(await top(answer));
});

test("a prompt rejection can be dismissed without changing the transcript", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await send(page, "contended, are you busy?");
  const notice = page.getByRole("alert").filter({ hasText: "Prompt rejected: Agent is already processing" });
  await expect(notice).toBeVisible();
  await expect(notice).toHaveClass(/notice-row/);
  await notice.getByRole("button", { name: "Dismiss notice", exact: true }).click();
  await expect(notice).toHaveCount(0);
  // The page must still be there: a hook-order crash used to blank everything and still satisfy the line above.
  await expect(page.getByRole("textbox", { name: /message/i }).first()).toBeVisible();
  await expect(page.getByTestId("turn").first()).toBeVisible();
  // Dismissal is a view action: the server's transcript and its original turn are unchanged.
  const snapshot = await (await page.request.get(`/api/chats/${page.url().split("#chat=")[1]}`)).json() as { items: Array<{ kind: string; text?: string }> };
  expect(snapshot.items.filter((item) => item.kind === "user").map((item) => item.text)).toEqual(["hello"]);
});

test("a background task's end is a row among the calls, with nothing to dismiss", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "jobend please");
  const card = page.getByTestId("turn").last().locator(".process-card");
  if ((await card.getByTestId("process-toggle").getAttribute("aria-expanded")) === "false") await card.getByTestId("process-toggle").click();
  const [done, failed] = [card.getByTestId("job-end-row").first(), card.getByTestId("job-end-row").last()];
  await expect(done).toContainText("Finished Nix build of 30 chained test steps");
  await expect(done).toContainText("in background");
  await expect(failed).toContainText("in background · exit 2");
  const warning = card.locator(".notice-row", { hasText: "Retrying the API call" });
  const call = card.getByTestId("tool-row").first();
  const box = async (l: ReturnType<typeof page.locator>) => (await l.boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };
  await expect.poll(async () => (await box(call)).height).toBeGreaterThan(20);
  const [row, words, facts] = [await box(call), await box(call.locator(".tool-sentence")), await box(call.locator(".tool-facts"))];
  for (const told of [done, failed]) {
    expect(Math.abs((await box(told)).height - row.height)).toBeLessThan(1.5);
    expect(Math.abs((await box(told.locator(".tool-sentence"))).x - words.x)).toBeLessThan(1);
    const end = await box(told.locator(".tool-facts"));
    expect(Math.abs(end.x + end.width - facts.x - facts.width)).toBeLessThan(1);
  }
  expect(Math.abs((await box(warning)).height - row.height)).toBeLessThan(1.5);
  expect(Math.abs((await box(warning.locator(".notice-text"))).x - words.x)).toBeLessThan(1);
  // No gap of its own either: each row starts where the one before it ended.
  const rows = await Promise.all([call, done].map(box));
  expect(Math.abs((rows[1]?.y ?? 0) - (rows[0]?.y ?? 0) - (rows[0]?.height ?? 0))).toBeLessThan(1.5);
  await expect(card.getByRole("button", { name: "Dismiss notice" })).toHaveCount(0);
});

test("a notice between replies draws as its own row, not an empty fold card", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "noticefold please");
  const turn = page.getByTestId("turn").last();
  const notice = turn.getByTestId("extension-message");
  await expect(notice).toContainText("Kendex background tasks:event");
  // The notice's stretch holds no tool, so no fold card wraps it: its rows draw inline.
  // (The command's own single-call card is still there, holding only its row.)
  expect(await turn.locator(".process-card").filter({ has: notice }).count()).toBe(0);
  const top = (l: ReturnType<typeof page.locator>) => l.boundingBox().then((b) => b?.y ?? 0);
  const replies = turn.getByTestId("interim-reply");
  // The notice sits between the two replies, in order.
  expect(await top(replies.first())).toBeLessThan(await top(notice));
  expect(await top(notice)).toBeLessThan(await top(replies.last()));
  await expect(turn.getByTestId("answer")).toContainText("Echo: noticefold please");
});

test("todos from the harness are the island's plan, a tree of the harness's own phases", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "make a todo list");
  // Shut, the island names the step under way and how far the plan is.
  await expect(page.getByTestId("island-pill")).toContainText("Ship the change");
  await expect(page.getByTestId("island-pill")).toContainText("1/3");
  const stack = await openIsland(page, "Plan");
  // The harness's phases are a tree: a numbered row with its count, the tasks under it. A finished one starts folded.
  const phases = stack.getByRole("list", { name: "Todo phases" });
  const finishedPhase = phases.getByRole("button", { name: /I\. Plan 1\/1/ });
  if ((await finishedPhase.getAttribute("aria-expanded")) !== "true") await finishedPhase.click();
  await expect(stack.locator(".stack-row")).toHaveCount(3);
  await expect(stack.getByText("Read the code")).toBeVisible();
  // A click folds a phase away.
  await finishedPhase.click();
  await expect(stack.getByText("Read the code")).toBeHidden();
  await finishedPhase.click();
  await expect(stack.getByText("Read the code")).toBeVisible();
  // The run has settled: the step left in progress shows a still mark, not a spinner.
  await expect(stack.getByRole("img", { name: "Started, not running now" })).toHaveCount(1);
  await expect(stack.locator(".todo-in_progress .spinner")).toHaveCount(0);
});

test("a rpiv-todo list shows in the status stack, and its call reads as the action it took", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "todolist");
  // The tool's result carries the whole list; the row says which action it was, not "the plan".
  await expect(page.locator('[data-tool="todo"] .tool-sentence')).toHaveText("Updated #2 to in progress");
  const stack = await openIsland(page, "Plan");
  await expect(stack).toContainText("1/3");
  await expect(stack.locator(".stack-row")).toHaveCount(3);
  await expect(stack).toContainText("Draw the reason inline");
  await expect(stack).toContainText("Run the suite");
});

test("the last Todos row keeps its padding inside the card's foot", async ({ page }) => {
  await signInAndOpen(page);
  // The context sheet's card: a phone keeps the todos there.
  const sheet = page.getByRole("dialog", { name: "Active chat context" });
  const rows = sheet.locator(".todo-row");
  const openTodos = async () => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.getByRole("button", { name: /^Expand chat context/ }).click();
    const head = sheet.getByRole("button", { name: /^Todos/ });
    if ((await head.getAttribute("aria-expanded")) !== "true") await head.click();
    await expect(rows).toHaveCount(3);
  };
  // A flat list whose last row was left in progress: a still clock, not a spinner, once the chat has settled.
  await newChat(page);
  await sendAndWait(page, "todolist tail");
  await openTodos();
  await expect(rows.last()).toHaveClass(/todo-in_progress/);
  await expect(rows.last().locator(".todo-stalled")).toHaveCount(1);
  await expect(rows.last().locator(".spinner")).toHaveCount(0);
  await expectTodoRowsInFoot(sheet);
  await sheet.getByRole("button", { name: "Close" }).click();
  await page.setViewportSize({ width: 1280, height: 720 });
  await expect(page.getByRole("button", { name: "New chat", exact: true })).toBeVisible();
  // A done tail is the same foot: no check on the last row is cut by the card's bottom radius.
  await newChat(page);
  await sendAndWait(page, "todolist finished");
  await openTodos();
  await expect(rows.last()).toHaveClass(/todo-completed/);
  await expectTodoRowsInFoot(sheet);
});

test("a long Working says why: the harness's own status line shows above the composer until it clears", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "please wait long for the provider");
  await expect(page.getByTestId("island-pill")).toContainText("Provider temporarily unavailable");
  await openIsland(page, "Activity");
  const line = page.getByTestId("harness-status");
  await expect(line).toHaveText("Provider temporarily unavailable — retrying in 2s (cycle 1/5)");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
  await expect(line).toHaveCount(0);
});

test("context ring, edited files, and the turn rail", async ({ page }) => {
  await signInAndOpen(page);
  await commandChat(page);
  // A fresh chat shows what fills the window, not zero-filled token and timing sections.
  await page.getByTestId("context-ring").click();
  await expect(page.getByRole("dialog", { name: "Context and usage" }).getByRole("region")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await sendAndWait(page, "please edit the app");
  await expect(page.getByTestId("changed-files")).toContainText("Edited 1 file");
  await expect(page.getByTestId("changed-files")).toContainText("src/app.ts");
  await expect(page.getByTestId("tool-row").last()).toContainText("src/app.ts");
  await expect(page.getByTestId("context-ring")).toBeVisible();
  await expect(page.getByTestId("context-ring")).toHaveAccessibleName(/^Context used: \d+% of .* · .* tokens used$/);
  // One panel: what fills the window, the session's tokens, and model timing.
  await page.getByTestId("context-ring").click();
  const panel = page.getByRole("dialog", { name: "Context and usage" });
  await expect(panel.getByRole("region", { name: "Context" })).toContainText(/of context used/);
  await expect(panel).not.toContainText("~");
  await expect(panel.locator(".usage-label")).toContainText(["System prompt", "Tool definitions", "Messages", "Cache hit"]);
  await expect(panel.getByRole("region", { name: "Tokens" })).toContainText("Tokens this session");
  await expect(panel.getByRole("region", { name: "Session" })).toContainText(/1 turn · \d+ steps?/);
  await expect(panel.getByRole("region", { name: "Session" })).toContainText(/Tokens per second\s*\d+ tok\/s/);
  await page.keyboard.press("Escape");
  await expect(panel).toBeHidden();
  await sendAndWait(page, "second turn");
  await sendAndWait(page, "third turn");
  const rail = page.getByRole("navigation", { name: "Jump to turn" });
  await expect(rail.getByRole("button")).toHaveCount(await prompts(page).count());
  await rail.getByRole("button").first().click();
  await expect(prompts(page).first()).toBeInViewport();
  // A rail jump scrolls only the conversation: it must never scroll the app frame
  // (`.app`/`.main`) up by the header's height, which left a blank band below the
  // composer. Regression for the turn-rail jump dragging the whole page.
  await expect.poll(async () =>
    page.evaluate(() => {
      const app = document.querySelector(".app");
      const main = document.querySelector(".main");
      // With the bug, scrollIntoView scrolls `.app` (its overflow shows a stray page
      // scrollbar) and `.main` slides up by the header's height (~-97), leaving a blank
      // band at the bottom.
      return {
        appScroll: Math.round((app as HTMLElement).scrollTop),
        mainTop: Math.round((main as HTMLElement).getBoundingClientRect().top),
      };
    }),
  ).toEqual({ appScroll: 0, mainTop: 0 });
});

test("chat text size comes from config.yml, read-only without a settings folder", async ({ page }) => {
  await signInAndOpen(page);
  await openSettings(page);
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("tab", { name: "Appearance", exact: true }).click();
  const slider = settings.getByRole("slider", { name: "Chat text size" });
  await expect(slider).toBeVisible();
  await expect(slider).toBeDisabled();
  await expect(settings.getByText("100%", { exact: true })).toBeVisible();
  await settings.getByRole("button", { name: "Close" }).click();
});

test("the stylix theme file drives colors and passes contrast", async ({ page }) => {
  await signInAndOpen(page);
  const bg = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  expect(bg).toBe("rgb(29, 32, 33)");
  const ratio = await page.evaluate(() => {
    const parse = (c: string) => (c.match(/\d+/g) ?? []).slice(0, 3).map(Number);
    const lum = (rgb: number[]) => {
      const [r, g, b] = rgb.map((v) => {
        const s = v / 255;
        return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
      }) as [number, number, number];
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const fg = lum(parse(getComputedStyle(document.body).color));
    const back = lum(parse(getComputedStyle(document.body).backgroundColor));
    return (Math.max(fg, back) + 0.05) / (Math.min(fg, back) + 0.05);
  });
  expect(ratio).toBeGreaterThanOrEqual(4.5);
  // Secondary text is readable where it actually sits: the page, cards, and chips.
  const muted = await page.evaluate(() => {
    const hex = (name: string) => {
      const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim().replace("#", "");
      return [0, 2, 4].map((i) => Number.parseInt(value.slice(i, i + 2), 16));
    };
    const lum = (rgb: number[]) => {
      const [r, g, b] = rgb.map((v) => {
        const s = v / 255;
        return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
      }) as [number, number, number];
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const ratio = (a: number[], b: number[]) => {
      const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x) as [number, number];
      return (hi + 0.05) / (lo + 0.05);
    };
    const fg = hex("--muted-text");
    return ["--bg", "--surface", "--surface-2"].map((name) => ratio(fg, hex(name)));
  });
  for (const value of muted) expect(value).toBeGreaterThanOrEqual(4.5);
  await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute("content", "#1d2021");
});

for (const viewport of [
  { width: 390, height: 844 },
  { width: 320, height: 640 },
]) {
  test(`mobile ${viewport.width}px: drawer, composer, no horizontal scroll`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await signInAndOpen(page, "beta");
    // Picking a project lands on the start screen; the drawer closed behind it.
    await expect(page.locator(".sidebar")).not.toBeInViewport();
    await newChat(page);
    await expect(page.locator(".sidebar")).not.toBeInViewport();
    await expect(page.locator(".status-bar")).toBeHidden();
    await sendAndWait(page, "hello from the phone tool");
    await expect(page.getByRole("textbox", { name: "Message" })).toBeInViewport();
    await expect(page.getByRole("button", { name: "Send", exact: true })).toBeInViewport();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow).toBeLessThanOrEqual(0);
    // The ring can wrap to the start of the control row; its panel stays on screen.
    await page.getByTestId("context-ring").click();
    const panel = page.getByRole("dialog", { name: "Context and usage" });
    await expect(panel).toBeVisible();
    const box = await panel.boundingBox();
    expect(box).not.toBeNull();
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(viewport.width);
    expect(box!.y).toBeGreaterThanOrEqual(0);
    await page.keyboard.press("Escape");
    await expect(panel).toBeHidden();
    await expect(page.getByRole("navigation", { name: "Jump to turn" })).toBeHidden();
    await showSidebar(page);
    await page.keyboard.press("Escape");
    await expect(page.locator(".sidebar")).not.toBeInViewport();
  });
}

test("work the agent does after writing its reply stays below the reply", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "the reply comes first, then afterreply");
  const turn = page.getByTestId("turn").last();
  const answer = turn.getByTestId("answer");
  const after = turn.getByTestId("work-after");
  await expect(answer).toContainText("The answer comes first.");
  await expect(after).toContainText("npm run lint");
  // In the page, not in the fold above.
  const reply = await answer.boundingBox();
  const work = await after.boundingBox();
  expect(work!.y).toBeGreaterThan(reply!.y);
});

test("several pending requests stack; answering the front one reveals the next", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask twice please");
  const card = page.getByTestId("approval-card");
  await expect(card).toContainText("1 more");
  await expect(card).toHaveClass(/behind-1/);
  const first = (await card.locator(".approval-headline").innerText()).trim();
  await card.getByRole("button", { name: "Approve" }).click();
  await expect(card.locator(".approval-headline")).not.toHaveText(first);
  await expect(card).not.toContainText("more");
  await card.getByRole("button", { name: "Approve" }).click();
  await expect(card).toHaveCount(0);
  await expect(status(page)).toHaveText("Idle", { timeout: 15_000 });
});

isolatedTest("the sidebar focuses the current project and opens its sessions across harnesses", async ({ page }) => {
  // Seven settled chats, two harness switches and two reloads exercise the same project list.
  test.setTimeout(60_000);
  // The grouped view: focus mode is a Projects-view behaviour (Recent is one list across projects).
  await useProjectsView(page);
  // Focus mode is for two projects or more: alpha gets a chat of its own, then this test works in beta.
  await signInAndOpen(page);
  await sendAndWait(page, "an alpha chat for the focus view");
  await signInAndOpen(page, "beta");
  await newChat(page, "Fake B");
  await sendAndWait(page, "xproj one");
  for (const text of ["xproj two", "xproj three", "xproj four", "xproj five", "xproj six"]) {
    await newChat(page, "Fake");
    await sendAndWait(page, text);
  }
  // While beta is open its sessions are the focused list, the selected harness's to begin with.
  await chooseHarness(page, "Fake");
  const list = page.locator(".focus-group");
  const focused = page.getByTestId("focused-project");
  await expect(focused.locator(".project-name")).toHaveText("beta");
  await expect(list.locator(".session-title").first()).toHaveText("xproj six");
  await expect(list.locator(".session")).toHaveCount(5);

  // The harness filter scopes it: only that harness's sessions of this folder show.
  await expect(list.locator(".session", { hasText: "xproj one" })).toHaveCount(0);
  await chooseHarness(page, "Fake B");
  await expect(focused.locator(".project-name")).toHaveText("beta");
  await expect(list.locator(".session")).toHaveCount(1);
  // The list is one harness, so it draws no mark column at all: the harness picker above names it once, and the
  // titles start on the row's own padding instead of a column held open for a mark that never comes.
  await expect(list).toHaveAttribute("data-marks", "none");
  const one = list.locator(".session", { hasText: "xproj one" }).first();
  await expect(one.locator(":scope > .harness-dot, :scope > .working-ring, :scope > .session-asking-dot")).toHaveCount(0);
  expect(
    await one.evaluate((el) => {
      const row = el.getBoundingClientRect();
      const title = el.querySelector(".session-title")?.getBoundingClientRect();
      return title ? Math.round((title.left - row.left) * 10) / 10 : null;
    }),
    "a one-harness row's title starts on its own padding",
  ).toBeCloseTo(10, 0);
  await expect(list.locator(".session", { hasText: "xproj six" })).toHaveCount(0);

  // A search covers every chat in one unscoped list: a Fake session in beta found from alpha's folder.
  await signInAndOpen(page, "alpha");
  await chooseHarness(page, "Fake");
  await expect(focused.locator(".project-name")).toHaveText("alpha");
  await page.getByRole("searchbox", { name: "Search sessions" }).fill("xproj four");
  await expect(page.locator(".session")).toHaveCount(1);
  await expect(page.locator(".session", { hasText: "xproj four" })).toBeVisible();
  await page.getByRole("searchbox", { name: "Search sessions" }).fill("xproj one");
  await expect(page.getByText("No matching sessions")).toBeVisible();
  await page.getByRole("searchbox", { name: "Search sessions" }).fill("");

  // All projects lists each folder, and opening a session in beta leaves that choice where it is: a list the
  // user picked holds, and only automatic following moves with the folder.
  await focused.locator(".focus-switch").click();
  await page.getByRole("menuitem", { name: "All projects" }).click();
  const groups = page.getByTestId("project-group");
  await expect(groups).toHaveCount(2);
  const beta = groups.filter({ has: page.locator(".project-name", { hasText: /^beta$/ }) });
  // The folded sessions of a folder open from "Show N more".
  await beta.getByRole("button", { name: /^Show \d+ more$/ }).click();
  await beta.locator(".session", { hasText: "xproj four" }).click();
  await expect(prompts(page)).toHaveText(["xproj four"]);
  await expect(page.locator(".chat-header .chat-path")).toHaveText("beta");
  await expect(focused).toHaveCount(0);
  await expect(groups).toHaveCount(2);

  // A reload follows the folder again, which is how the focused list comes back.
  await page.reload();
  await expect(page.getByTestId("focused-project").locator(".project-name")).toHaveText("beta");
  await expect(list.locator(".session")).toHaveCount(5);
  // A session moves inside its date section from its menu, and keeps its place for every device.
  await list.getByRole("button", { name: "More for xproj five" }).click();
  await page.getByRole("menuitem", { name: "Move up" }).click();
  await expect(list.locator(".session-title").first()).toHaveText("xproj five");
  await page.reload();
  await expect(page.getByTestId("focused-project").locator(".project-name")).toHaveText("beta");
  await expect(list.locator(".session-title").first()).toHaveText("xproj five");
});

/**
 * Click something in the sidebar and report the transform the session list's
 * slide starts from. Sampled inside the page: a 190 ms move is gone before a
 * Playwright round trip can see it.
 */
async function slideFrom(page: Page, selector: string, then?: string): Promise<string> {
  return page.evaluate(async ([sel, next]) => {
    const el = document.querySelector(".session-list");
    // A slide already running (the folder opened moments ago) would be read instead.
    for (const a of el?.getAnimations() ?? []) a.cancel();
    (document.querySelector(sel as string) as HTMLElement | null)?.click();
    if (next) {
      // A menu opens on that click: the choice that moves the list is its first item.
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      (document.querySelector(next as string) as HTMLElement | null)?.click();
    }
    // Opening a folder can take a request first; wait up to ~2.5 s for the slide.
    for (let i = 0; i < 150; i++) {
      const a = el?.getAnimations()[0];
      if (a) return String((a.effect as KeyframeEffect | null)?.getKeyframes()[0]?.transform ?? "");
      await new Promise((r) => requestAnimationFrame(r));
    }
    return "none";
  }, [selector, then]);
}

test("the sidebar's list slides back when it returns to all projects", async ({ page }) => {
  await useProjectsView(page);
  // Focus mode is for two projects or more: a chat in each, then work in alpha.
  await signInAndOpen(page, "beta");
  await sendAndWait(page, "a beta chat for the focus slide");
  await signInAndOpen(page);
  await sendAndWait(page, "an alpha chat for the focus slide");
  // Back out to all projects: the list comes from the left.
  expect(await slideFrom(page, '[data-testid="focused-project"] .focus-switch', '[role="menuitem"]')).toBe("translateX(-22px)");
  await expect(page.getByTestId("focused-project")).toHaveCount(0);
  // Into another folder, then ask for reduced motion: it returns the same way, without the slide.
  await page.getByRole("button", { name: "New chat", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "Choose a project folder" });
  await picker.getByLabel("Or type a path").fill(`${process.env.AWUI_E2E_ROOT as string}/beta`);
  await picker.getByRole("button", { name: "Open", exact: true }).click();
  await expect(page.getByTestId("focused-project").locator(".project-name")).toHaveText("beta");
  await page.emulateMedia({ reducedMotion: "reduce" });
  expect(await slideFrom(page, '[data-testid="focused-project"] .focus-switch', '[role="menuitem"]')).toBe("none");
  await expect(page.getByTestId("focused-project")).toHaveCount(0);
});

test("a deploy while the page stays open offers a reload", async ({ page, request }) => {
  await signInAndOpen(page);
  const { build } = (await (await request.get("/api/health")).json()) as { build: string };
  // The server now serves another build; the page still runs the one it loaded.
  await page.route("**/api/health", (route) => route.fulfill({ json: { ok: true, build: `${build}-next` } }));
  // What happens when the app comes back to the foreground (an installed PWA has no reload button).
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(page.getByText("A new build is available.")).toBeVisible();
  // The palette carries the same escape hatch for a keyboard without a reload key.
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("reload the app");
  await expect(page.getByRole("option", { name: /Reload the app/ })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.unroute("**/api/health");
  await page.getByRole("button", { name: "Reload", exact: true }).click();
  // Reloaded onto the real build: the strip is gone.
  await expect(page.getByText("A new build is available.")).toHaveCount(0);
});

test("a working session wears its ring in the sidebar, also while another chat is open", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow spinner run");
  const row = page.locator(".session", { hasText: "slow spinner run" });
  await expect(row.getByRole("img", { name: "Working" })).toBeVisible();
  // Switch away: the run carries on in the background, in the Working section, and spins there until
  // it settles; then it is back in its project. The section is open by default, so its row is on screen.
  await newChat(page);
  const working = page.getByTestId("working-group");
  await expect(working.locator(".working-ring").first()).toBeVisible();
  // One moving thing per run: the head's mark stands for its rows and holds still, and the row under it
  // swells on the app's working clock (motion.css's working-pulse), never a spinner of its own.
  await expect(working.locator(".working-ring").first(), "the head's ring holds still").toHaveCSS("animation-name", "none");
  await expect(working.locator(".session", { hasText: "slow spinner run" }).locator(".working-ring"), "the row's ring swells").toHaveCSS("animation-name", "working-pulse");
  await expect(working.getByRole("button", { name: /^Working, \d+ sessions?$/ })).toHaveAttribute("aria-expanded", "true");
  await expect(working.locator(".session", { hasText: "slow spinner run" }).getByRole("img", { name: "Working" })).toBeVisible();
  // This row leaves the section when its run settles. The section itself can outlive it: the suite shares one
  // server, and a chat another spec left running keeps a Working head on screen.
  await expect(working.locator(".session-item", { hasText: "slow spinner run" }), "the settled run leaves Working").toHaveCount(0, { timeout: 15_000 });
  await expect(row.getByRole("img", { name: "Working" })).toHaveCount(0);
  // Settled, the row is an ordinary one again: its age is back in place of the run's word, and no green
  // "live" dot marks it as open here.
  await expect(row.locator(".session-state")).toHaveCount(0);
  await expect(row.locator(".session-time")).toBeVisible();
  await expect(page.locator(".live-dot")).toHaveCount(0);
});

test("/ opens the command menu: it filters, completes, runs, and closes", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await sendAndWait(page, "showcase");
  const box = page.getByRole("textbox", { name: "Message" });
  const menu = page.getByRole("listbox", { name: "Commands" });
  await box.fill("/");
  // Skills wait under "$", not here.
  await expect(menu.getByRole("option")).toHaveText([/^\/new/, /^\/btw/, /^\/side/, /^\/compact/, /^\/rename/, /^\/fake-status/]);
  // Typing filters; Enter completes the highlighted command, a second Enter runs it.
  await box.pressSequentially("fake");
  await expect(menu.getByRole("option")).toHaveCount(1);
  await box.press("Enter");
  await expectDraft(box).toBe("/fake-status ");
  await expect(menu).toBeHidden();
  await box.press("Enter");
  await expect(prompts(page).last()).toHaveText("/fake-status");
  await expect(page.getByText("fake status: all good")).toBeVisible();
  await expect(status(page)).toHaveText("Idle");
  // An app command, the same on every harness.
  await box.fill("/rename Better title");
  await box.press("Enter");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Better title");
  // Esc closes the menu and keeps the text.
  // The transcript has enough content for its bottom fade now: the menu is a sibling of the conversation, not a child,
  // so it sits in the same stacking context and above that fade (z 2), not on the page under it.
  await expect(page.locator(".composer")).toHaveCSS("z-index", "3");
  await box.fill("/re");
  await expect(menu).toBeVisible();
  await box.press("Escape");
  await expect(menu).toBeHidden();
  await expectDraft(box).toBe("/re");
});

test("a finished turn forks into a new chat holding just that turn", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first question");
  await sendAndWait(page, "second question");
  await expect(prompts(page)).toHaveText(["first question", "second question"]);
  // Forking lives in a finished answer's ⋯ menu; the copy opens in its place.
  const first = page.getByTestId("turn").first();
  await first.getByRole("button", { name: "More actions for this reply" }).click();
  await first.getByRole("menuitem", { name: "Fork from here" }).click();
  await expect(prompts(page)).toHaveText(["first question"]);
  await expect(status(page)).toHaveText("Idle");
  await expect(page.getByTestId("turn")).toHaveCount(1);
});

test("composer harness chip hands the chat off to another harness", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  await expect(prompts(page)).toHaveText(["first tool question"]);
  // The chip shows the current harness; its menu lists the others.
  await page.getByRole("button", { name: "Hand off from Fake to another harness", exact: true }).click();
  const targets = page.getByRole("listbox", { name: "Hand off to" });
  // The chat's own harness is offered only for a linked computer; a target says how it continues.
  await expect(targets.getByRole("option", { name: "Fake", exact: true })).toContainText("Continue on another computer");
  await expect(targets.getByRole("option", { name: "Fake B", exact: true })).toContainText("Sends it as it is");
  await targets.getByRole("option", { name: "Fake B", exact: true }).click();
  // Picking only opens the dialog: the chat has not moved, and Hand off has the focus, so Enter is the fast path.
  const dialog = page.getByRole("dialog", { name: "Hand off to Fake B" });
  await expect(dialog).toBeVisible();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake");
  await expect(dialog.getByRole("radio", { name: /Send it as it is/ })).toBeChecked();
  await expect(dialog.getByRole("radio", { name: /Send it compacted/ })).not.toBeChecked();
  await expect(dialog.getByRole("button", { name: "Hand off", exact: true })).toBeFocused();
  // Fake B takes a model, so the dialog offers one; left alone, the new chat starts on its own default.
  await expect(dialog.getByTestId("model-picker")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  await expect(prompts(page)).toHaveText(["first tool question"]);
  await expect(status(page)).toHaveText("Idle");
  await expect(page.getByText(/^Continued from Fake · copied 1 turn/)).toBeVisible();
  await expect(page.getByText(/model reset to default/)).toHaveCount(0);
});

test("the chat a handoff left says where it went, and opens it", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  // This test names the chat it leaves, so the list cannot offer a same-titled session another test left behind.
  const source = decodeURIComponent(new URL(page.url()).hash.replace(/^#chat=/, ""));
  // Hand off by the fast path: the dialog opens on Hand off, and Enter confirms the copy.
  await page.getByRole("button", { name: "Hand off from Fake to another harness", exact: true }).click();
  await page.getByRole("listbox", { name: "Hand off to" }).getByRole("option", { name: "Fake B", exact: true }).click();
  await page.keyboard.press("Enter");
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  // The new chat opens by saying where it came from; its first prompt then runs there.
  await expect(page.getByText(/^Continued from Fake · copied 1 turn/)).toBeVisible();
  // Name both chats, so the list offers one row each whatever other tests left behind.
  const carried = decodeURIComponent(new URL(page.url()).hash.replace(/^#chat=/, ""));
  expect(await page.request.post(`/api/chats/${carried}/rename`, { data: { name: "Carried over" } })).toBeOK();
  expect(await page.request.post(`/api/chats/${source}/rename`, { data: { name: "Left behind" } })).toBeOK();
  // The chat that was left is still the server's, and the list reopens it as it is: it names the new chat there.
  await showSidebar(page);
  await page.locator(".session", { hasText: "Left behind" }).click();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake");
  await expect(page.getByText("Continued in Fake B", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Open the chat this one continued in" }).click();
  // Beside it, the new chat shows its own opening line.
  const beside = page.locator("section.side-pane");
  await expect(beside.locator(".side-sub .badge")).toHaveText("Fake B");
  await expect(beside.getByText(/^Continued from Fake · copied 1 turn/)).toBeVisible();
});

test("the handoff dialog can be cancelled and leaves the chat as it was", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  await page.getByRole("button", { name: "Hand off from Fake to another harness", exact: true }).click();
  await page.getByRole("listbox", { name: "Hand off to" }).getByRole("option", { name: "Fake B", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Hand off to Fake B" });
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake");
  // Escape does the same.
  await page.getByRole("button", { name: "Hand off from Fake to another harness", exact: true }).click();
  await page.getByRole("listbox", { name: "Hand off to" }).getByRole("option", { name: "Fake B", exact: true }).click();
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake");
  await expect(page.getByText(/Continued (?:in|from)/)).toHaveCount(0);
});

test("the handoff dialog sends a summary and the draft to the model it was told", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  await page.getByRole("textbox", { name: "Message" }).fill("now finish it");
  await page.getByRole("button", { name: "Hand off from Fake to another harness", exact: true }).click();
  await page.getByRole("listbox", { name: "Hand off to" }).getByRole("option", { name: "Fake B", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Hand off to Fake B" });
  await expect(dialog.getByText("Your draft goes with it as the first request.")).toBeVisible();
  await dialog.getByRole("radio", { name: /Send it compacted/ }).check();
  await dialog.getByTestId("model-picker").click();
  await page.getByRole("dialog", { name: "Choose a model" }).getByRole("option", { name: /Fake Slow/ }).click();
  await expect(dialog.getByTestId("model-picker")).toContainText("Fake Slow");
  await dialog.getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  await expect(page.getByText(/^Continued from Fake · summary of 1 turn · Fake Slow/)).toBeVisible();
  // One prompt, framed as context, ending on the draft; no copied turns.
  await expect(prompts(page)).toHaveCount(1);
  await expect(prompts(page).first()).toContainText("continuing here from Fake");
  await expect(prompts(page).first()).toContainText("now finish it");
  await expect(page.getByTestId("model-picker")).toContainText("Fake Slow");
});

test("a failed handoff stays in the dialog with its reason, and a retry of the same choice keeps its key", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  const keys: string[] = [];
  let calls = 0;
  await page.route("**/api/chats/*/handoff", async (route) => {
    calls += 1;
    keys.push(route.request().headers()["idempotency-key"] ?? "");
    // The server answers an error; then the answer is lost on the way; then the request goes through.
    if (calls === 1) return route.fulfill({ status: 502, contentType: "application/json", body: JSON.stringify({ error: "It would not start.", code: "handoff_failed" }) });
    if (calls === 2) return route.abort();
    return route.continue();
  });
  await page.getByRole("button", { name: "Hand off from Fake to another harness", exact: true }).click();
  await page.getByRole("listbox", { name: "Hand off to" }).getByRole("option", { name: "Fake B", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Hand off to Fake B" });
  await dialog.getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(dialog.getByRole("alert")).toHaveText("Fake B could not start: It would not start. This chat is unchanged.");
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake");
  await dialog.getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(dialog.getByRole("alert")).toContainText("Cannot reach the server");
  await dialog.getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  expect(calls).toBe(3);
  // A 502 is no answer worth keeping, so its retry is the same confirmation; a lost one is the same too.
  expect(new Set(keys).size).toBe(1);
  expect(keys[0]).not.toBe("");
});

/** Open the handoff dialog for Fake B from the composer chip. */
async function openHandoffToFakeB(page: Page) {
  await page.getByRole("button", { name: "Hand off from Fake to another harness", exact: true }).click();
  await page.getByRole("listbox", { name: "Hand off to" }).getByRole("option", { name: "Fake B", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Hand off to Fake B" });
  await expect(dialog).toBeVisible();
  return dialog;
}

test("the handoff dialog has a model write the summary, shows the time it takes, and the new chat's line names the writer", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  // Hold the request so the progress is there to read.
  await page.route("**/api/chats/*/handoff", async (route) => {
    if (route.request().method() !== "POST") return route.continue();
    await new Promise((r) => setTimeout(r, 1800));
    return route.continue();
  });
  const dialog = await openHandoffToFakeB(page);
  const write = dialog.getByRole("checkbox", { name: /Have a model write it/ });
  // Under the copy there is no such box, so a copy can never carry a writer.
  await expect(write).toHaveCount(0);
  await dialog.getByRole("radio", { name: /Send it compacted/ }).check();
  // Off until asked for, and the writer's pickers wait for the tick.
  await expect(write).not.toBeChecked();
  await expect(dialog.getByRole("group", { name: "Writer" })).toHaveCount(0);
  await expect(dialog.getByText("Slower. Uses tokens. The writer reads this chat.")).toBeVisible();
  await write.check();
  // The chat's own harness writes it by default, and its model is the one to choose from.
  const writer = dialog.getByRole("group", { name: "Writer" });
  await expect(selectField(writer, "Writer harness")).toHaveAttribute("data-value", "fake");
  await expect(writer.getByTestId("model-picker")).toBeVisible();
  await dialog.getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(dialog.getByRole("button", { name: /^Writing the summary… 0:0\d$/ })).toBeVisible();
  await expect(dialog.getByRole("status")).toHaveText(/^Writing the summary… 0:0\d$/);
  await expect(dialog.getByRole("button", { name: "Stop", exact: true })).toBeVisible();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  await expect(page.getByText(/^Continued from Fake · summary of 1 turn written by Fake/)).toBeVisible();
  // The target's first message is the written briefing; the box is remembered for next time.
  await expect(prompts(page).first()).toContainText("written by Fake");
  await expect(prompts(page).first()).toContainText("Fake writer briefing");
  expect(await page.evaluate(() => localStorage.getItem("awui.handoffWrite"))).toBe("true");
});

test("a writer that fails falls back to the summary from code and the line says why", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "brieffail please");
  const dialog = await openHandoffToFakeB(page);
  await dialog.getByRole("radio", { name: /Send it compacted/ }).check();
  await dialog.getByRole("checkbox", { name: /Have a model write it/ }).check();
  await dialog.getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  await expect(page.getByText(/^Continued from Fake · summary of 1 turn.*no written summary \(Fake failed to write it: The fake writer failed\)/)).toBeVisible();
  // The code-built record went instead.
  await expect(prompts(page).first()).toContainText("continuing here from Fake");
  await expect(prompts(page).first()).not.toContainText("Fake writer briefing");
});

test("Stop cancels a writer: no new chat, the reason in the dialog, and the dialog can try again", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "briefslow please");
  const dialog = await openHandoffToFakeB(page);
  await dialog.getByRole("radio", { name: /Send it compacted/ }).check();
  await dialog.getByRole("checkbox", { name: /Have a model write it/ }).check();
  await dialog.getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(dialog.getByRole("button", { name: /^Writing the summary… / })).toBeVisible();
  await dialog.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(dialog.getByRole("alert")).toHaveText("The handoff was stopped and no new chat was made. This chat is unchanged.");
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake");
  await expect(page.getByText(/Continued (?:in|from)/)).toHaveCount(0);
  // Ready to go again.
  await expect(dialog.getByRole("button", { name: "Hand off", exact: true })).toBeEnabled();
  await expect(dialog.getByRole("button", { name: "Stop", exact: true })).toHaveCount(0);
});

test("a Stop that comes too late says so, and the handoff it could not cancel still opens its chat", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  // The new chat is already being made, so the Stop has nothing left to cancel; the request goes on to finish.
  await page.route("**/api/chats/*/handoff", async (route) => {
    if (route.request().method() === "DELETE") {
      return route.fulfill({ status: 404, contentType: "application/json", body: JSON.stringify({ error: "No handoff writer is waiting to be stopped for this chat", code: "no_handoff_writer" }) });
    }
    await new Promise((r) => setTimeout(r, 1200));
    return route.continue();
  });
  const dialog = await openHandoffToFakeB(page);
  await dialog.getByRole("radio", { name: /Send it compacted/ }).check();
  await dialog.getByRole("checkbox", { name: /Have a model write it/ }).check();
  await dialog.getByRole("button", { name: "Hand off", exact: true }).click();
  await dialog.getByRole("button", { name: "Stop", exact: true }).click();
  // The 404 is not swallowed: the button is off "Stopping…", and the note says what happened (and is announced).
  await expect(dialog.locator("p.handoff-note")).toHaveText("Too late to stop: the new chat is being made.");
  await expect(dialog.getByRole("status")).toHaveText("Too late to stop: the new chat is being made.");
  await expect(dialog.getByRole("button", { name: "Stop", exact: true })).toBeEnabled();
  // The handoff still completes, as the server's own answer says.
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  await expect(page.getByText(/^Continued from Fake · summary of 1 turn written by Fake/)).toBeVisible();
});

test("a copy handoff carries no writer, and a summary carries only the one that was asked for", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  // The tick is remembered per device from an earlier written handoff; a copy must not pick it up.
  await page.evaluate(() => localStorage.setItem("awui.handoffWrite", "true"));
  const bodies: Record<string, unknown>[] = [];
  await page.route("**/api/chats/*/handoff", async (route) => {
    if (route.request().method() !== "POST") return route.continue();
    bodies.push(JSON.parse(route.request().postData() ?? "{}") as Record<string, unknown>);
    return route.continue();
  });
  // A copy sends the how and nothing that names a writer.
  const copy = await openHandoffToFakeB(page);
  await expect(copy.getByRole("radio", { name: /Send it as it is/ })).toBeChecked();
  await copy.getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  expect(bodies).toHaveLength(1);
  expect(bodies[0]).toMatchObject({ harness: "fake-b", how: "copy" });
  expect(bodies[0]).not.toHaveProperty("writer");
  // The remembered tick with a summary sends the server's own choice of writer, not a harness.
  await newChat(page, "Fake");
  await sendAndWait(page, "first tool question");
  const summary = await openHandoffToFakeB(page);
  await summary.getByRole("radio", { name: /Send it compacted/ }).check();
  await expect(summary.getByRole("checkbox", { name: /Have a model write it/ })).toBeChecked();
  await summary.getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  expect(bodies).toHaveLength(2);
  expect(bodies[1]).toMatchObject({ harness: "fake-b", how: "summary", writer: {} });
  // A named writer goes as the harness it names.
  await newChat(page, "Fake");
  await sendAndWait(page, "first tool question");
  const named = await openHandoffToFakeB(page);
  await named.getByRole("radio", { name: /Send it compacted/ }).check();
  await pickOption(named.getByRole("group", { name: "Writer" }), "Writer harness", "Fake B");
  await named.getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  expect(bodies).toHaveLength(3);
  expect(bodies[2]).toMatchObject({ harness: "fake-b", how: "summary", writer: { harness: "fake-b" } });
});

test("a limited chat hands the writing to the target, and says so", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  // The page reads who is limited from /api/limits: Fake is.
  await page.route("**/api/limits**", (route) =>
    route.fulfill({ contentType: "application/json", body: JSON.stringify({ accounts: [{ id: "fake-acct", source: "Fake", provider: "fake", windows: [], limited: true, at: Date.now() }], errors: [] }) }),
  );
  const dialog = await openHandoffToFakeB(page);
  await dialog.getByRole("radio", { name: /Send it compacted/ }).check();
  await dialog.getByRole("checkbox", { name: /Have a model write it/ }).check();
  await expect(dialog.getByText("Fake is limited. Fake B writes it.")).toBeVisible();
  await expect(selectField(dialog, "Writer harness")).toHaveAttribute("data-value", "fake-b");
  // Both limited: no one writes, with the reason, and the box is off.
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await page.unroute("**/api/limits**");
  await page.route("**/api/limits**", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify({ accounts: ["Fake", "Fake B"].map((source) => ({ id: `${source}-acct`, source, provider: "fake", windows: [], limited: true, at: Date.now() })), errors: [] }),
    }),
  );
  const again = await openHandoffToFakeB(page);
  await again.getByRole("radio", { name: /Send it compacted/ }).check();
  await expect(again.getByRole("checkbox", { name: /Have a model write it/ })).toBeDisabled();
  await expect(again.getByText("Fake and Fake B have both reached a usage limit.")).toBeVisible();
});

test("a harness that cannot keep past turns defaults to the compacted summary and still takes the whole chat", async ({ page }) => {
  // Every harness of this server can import turns, so the page is told that OpenCode cannot, as Grok and ACP agents declare.
  await page.route("**/api/bootstrap", async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    body.harnesses.find((h: { id: string }) => h.id === "opencode").capabilities.supportsHandoff = false;
    await route.fulfill({ response, json: body });
  });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  await page.getByRole("button", { name: "Hand off from Fake to another harness", exact: true }).click();
  const menu = page.getByRole("listbox", { name: "Hand off to" });
  await expect(menu.getByRole("option", { name: "OpenCode", exact: true })).toContainText("Sends it compacted");
  await menu.getByRole("option", { name: "OpenCode", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Hand off to OpenCode" });
  await expect(dialog.getByRole("radio", { name: /Send it as it is/ })).toBeEnabled();
  await expect(dialog.getByRole("radio", { name: /Send it compacted/ })).toBeChecked();
  await dialog.getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(page.locator(".chat-sub .badge")).toHaveText("OpenCode");
  await expect(page.getByText(/^Continued from Fake · summary of 1 turn/)).toBeVisible();
});

test("the handoff dialog offers a linked computer, and a continue opens its remote chat", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  // The shared Node server has no /api/computers: this dialog's list is mocked, and the
  // continue route answers what the Rust transfer route answers (its snapshot's chat id).
  await page.route("**/api/computers", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify({
        self: { name: "here", enabled: true, reachableOn: null, port: 1, fingerprint: "fp", address: null },
        computers: [
          { id: "desk1234", name: "Desk", nickname: "Desk", state: "online", paused: false, grant: { level: "see_sessions" }, outboundGrant: { level: "full_control" }, createdAt: 0, lastSeen: Date.now() },
          { id: "lap9", name: "Lap", nickname: null, state: "offline", paused: false, grant: { level: "see_sessions" }, outboundGrant: { level: "full_control" }, createdAt: 0, lastSeen: null },
          { id: "old2", name: "Old", nickname: null, state: "online", paused: false, grant: { level: "see_sessions" }, outboundGrant: { level: "see_sessions" }, createdAt: 0, lastSeen: Date.now() },
        ],
        pairing: null,
        pending: [],
        approvals: [],
      }),
    }),
  );
  let harnesses = [{ id: "fake", available: true }, { id: "fake-b", available: false }];
  await page.route("**/api/computers/desk1234/catalog", (route) =>
    route.fulfill({ contentType: "application/json", body: JSON.stringify({ harnesses, folders: [{ id: "w1", name: "demo", path: "/home/desk/demo" }] }) }),
  );
  let continued: Record<string, unknown> | null = null;
  await page.route("**/api/chats/*/computers/*/continue", async (route) => {
    continued = JSON.parse(route.request().postData() ?? "{}") as Record<string, unknown>;
    return route.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ chatId: "r-desk1234-remote", snapshot: { chatId: "r-desk1234-remote", harnessId: "fake", sessionId: null, workspace: { id: "w1", path: "/home/desk/demo", name: "demo" }, title: "first tool question", status: "idle", items: [], queue: { steering: [], followUp: [] }, pending: [], config: { models: [] }, capabilities: {}, extensionStatus: {}, context: null, usage: null, todos: [], checkpoints: [], chain: [], chainPaused: null, continueAt: null, viewers: 0, contextHistory: [], generation: 0, lastEventId: 0, limitedAccounts: [], computer: { id: "desk1234", name: "Desk", state: "online" } } }) });
  });
  // Fake B cannot start there: said, and the chat is never sent to another harness instead.
  let dialog = await openHandoffToFakeB(page);
  await dialog.getByRole("radio", { name: /Continue on…/ }).check();
  await expect(dialog.getByText("Fake B is not available on Desk.")).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Continue on…", exact: true })).toBeDisabled();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  harnesses = [{ id: "fake", available: true }, { id: "fake-b", available: true }];
  dialog = await openHandoffToFakeB(page);
  // The destination list sits beside the harness choice; a computer the other side refused is disabled with its reason.
  const destination = dialog.getByRole("group", { name: "Destination" });
  await expect(destination.getByRole("radio", { name: /Continue on…/ })).toBeVisible();
  await destination.getByRole("radio", { name: /Continue on…/ }).check();
  const revealed = dialog.locator(".handoff-repository");
  await expect(revealed).toBeVisible();
  // One first online computer is picked, its folders suggested; the offline one is refused.
  const computer = selectField(revealed, "Computer");
  await expect(computer).toHaveAttribute("data-value", "desk1234");
  await computer.click();
  const computers = revealed.getByRole("listbox", { name: "Computer" });
  await expect(computers.getByRole("option").filter({ hasText: /Offline/ })).toHaveAttribute("aria-disabled", "true");
  await expect(computers.getByRole("option").filter({ hasText: /full control with agent access/ })).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Escape");
  await expect(computers).toHaveCount(0);
  await expect(revealed.getByRole("combobox", { name: "Repository" })).toHaveValue("/home/desk/demo");
  // The submit button names the transfer, not a handoff, and the request carries the choice.
  await expect(dialog.getByRole("button", { name: "Continue on…", exact: true })).toBeEnabled();
  await dialog.getByRole("button", { name: "Continue on…", exact: true }).click();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake");
  expect(continued).toMatchObject({ how: "copy", whole: true, targetRepo: "/home/desk/demo", harness: "fake-b" });
  await expect(page.getByRole("heading", { name: "first tool question" })).toBeVisible();
});

test("the chat's own harness continues it on another computer", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  await page.route("**/api/computers", (route) =>
    route.fulfill({ contentType: "application/json", body: JSON.stringify({ self: null, computers: [{ id: "desk1234", name: "Desk", nickname: null, state: "online", paused: false, grant: { level: "see_sessions" }, outboundGrant: { level: "full_control" }, createdAt: 0, lastSeen: null }], pairing: null, pending: [], approvals: [] }) }),
  );
  await page.route("**/api/computers/desk1234/catalog", (route) =>
    route.fulfill({ contentType: "application/json", body: JSON.stringify({ harnesses: [{ id: "fake", available: true }], folders: [{ id: "w1", name: "demo", path: "/home/desk/demo" }] }) }),
  );
  let continued: Record<string, unknown> | null = null;
  await page.route("**/api/chats/*/computers/desk1234/continue", (route) => {
    continued = JSON.parse(route.request().postData() ?? "{}") as Record<string, unknown>;
    return route.fulfill({ status: 409, contentType: "application/json", body: JSON.stringify({ error: "Desk is busy", code: "busy" }) });
  });
  await page.getByRole("button", { name: "Hand off from Fake to another harness", exact: true }).click();
  await page.getByRole("listbox", { name: "Hand off to" }).getByRole("option", { name: "Fake", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Continue on another computer" });
  // This computer already runs it, so the linked one is the only destination and is chosen already.
  await expect(dialog.getByRole("group", { name: "Destination" }).getByRole("radio")).toHaveCount(1);
  await expect(dialog.getByRole("combobox", { name: "Repository" })).toHaveValue("/home/desk/demo");
  await dialog.getByRole("button", { name: "Continue on…", exact: true }).click();
  await expect(dialog.getByRole("alert")).toHaveText("Desk is busy");
  expect(continued).toMatchObject({ how: "copy", whole: true, targetRepo: "/home/desk/demo", harness: "fake" });
});

test("a remote chat's menu offers Bring back, and its toast says what landed", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  // A continued chat's snapshot carries the linked computer and the r- id; its deep link
  // resolves through the same /api/chats/link the app reads.
  await page.route("**/api/chats/link/r-desk1234-remote", (route) => route.fulfill({ contentType: "application/json", body: JSON.stringify({ chatId: "r-desk1234-remote" }) }));
  await page.route("**/api/chats/r-desk1234-remote/bring-back", (route) =>
    route.fulfill({ contentType: "application/json", body: JSON.stringify({ ref: "refs/remotes/link-desk/main", head: "abc", size: 4096 }) }),
  );
  await page.route("**/api/chats/r-desk1234-remote", (route) =>
    route.fulfill({ contentType: "application/json", body: JSON.stringify({ chatId: "r-desk1234-remote", harnessId: "fake", sessionId: null, workspace: { id: "w1", path: "/home/desk/demo", name: "demo" }, title: "first tool question", status: "idle", items: [], queue: { steering: [], followUp: [] }, pending: [], config: { models: [] }, capabilities: {}, extensionStatus: {}, context: null, usage: null, todos: [], checkpoints: [], chain: [], chainPaused: null, continueAt: null, viewers: 0, contextHistory: [], generation: 0, lastEventId: 0, limitedAccounts: [], computer: { id: "desk1234", name: "Desk", state: "online" } }) }),
  );
  // Below the split width the resolved chat takes the main pane, where the menu lives.
  await page.setViewportSize({ width: 1100, height: 800 });
  await page.goto("/#chat=r-desk1234-remote");
  await expect(page.getByRole("button", { name: "Chat actions" })).toBeVisible({ timeout: 15_000 });
  await page.getByRole("button", { name: "Chat actions" }).click();
  await page.getByRole("menuitem", { name: "Bring back", exact: true }).click();
  await expect(page.getByText(/Brought back refs\/remotes\/link-desk\/main \(4,096 bytes\)/)).toBeVisible();
});

test("a source chat says it continued on a linked computer, and its notice offers Bring back", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tool question");
  // The source chat after a continue-on: the Rust server posts a notice with the bring-back action and
  // the remote proxy chat's id (an r- id carrying the linked computer). Its GET answers that snapshot; the
  // deep link resolves through /api/chats/link as the app reads it.
  await page.route("**/api/chats/link/r-desk1234-source", (route) => route.fulfill({ contentType: "application/json", body: JSON.stringify({ chatId: "r-desk1234-source" }) }));
  let asked: string | null = null;
  await page.route("**/api/chats/r-desk1234-remote/bring-back", (route) => {
    asked = route.request().url();
    return route.fulfill({ contentType: "application/json", body: JSON.stringify({ ref: "refs/awui/from/desk/abc", size: 2048 }) });
  });
  await page.route("**/api/chats/r-desk1234-source", (route) =>
    route.fulfill({ contentType: "application/json", body: JSON.stringify({
      chatId: "r-desk1234-source", harnessId: "fake", sessionId: null, workspace: { id: "w1", path: "/home/desk/demo", name: "demo" }, title: "first tool question", status: "idle",
      items: [
        { kind: "user", id: "u1", text: "first tool question", at: 1000 },
        { kind: "assistant", id: "a1", text: "Echo: first tool question", thinking: "", streaming: false, at: 1200, endedAt: 1400 },
        { kind: "notice", id: "n-continue", level: "info", text: "Continued on Desk · work in /home/desk/demo/.awui/worktrees/continue-abc", chatId: "r-desk1234-remote", action: { kind: "bring-back" }, ambient: true, at: 2000 },
      ],
      queue: { steering: [], followUp: [] }, pending: [], config: { models: [] }, capabilities: {}, extensionStatus: {}, context: null, usage: null, todos: [], checkpoints: [], chain: [], chainPaused: null, continueAt: null, viewers: 0, contextHistory: [], generation: 0, lastEventId: 0, limitedAccounts: [],
    }) }),
  );
  await page.setViewportSize({ width: 1100, height: 800 });
  await page.goto("/#chat=r-desk1234-source");
  const bring = page.getByRole("button", { name: "Bring back the work this chat did there as a ref" });
  await expect(bring).toBeVisible({ timeout: 15_000 });
  await expect(page.getByText(/^Continued on Desk · work in /)).toBeVisible();
  await expect(bring).toHaveText("Bring back");
  await bring.click();
  await expect(page.getByText(/Brought back refs\/awui\/from\/desk\/abc \(2,048 bytes\)/)).toBeVisible();
  expect(asked).toContain("/api/chats/r-desk1234-remote/bring-back");
});

const PNG_1X1 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

test("image paste inserts real inline # tags and keeps attachment identity across removals", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page, "Fake B");
  const box = page.getByRole("textbox", { name: "Message" });
  const strip = page.getByRole("list", { name: "Attached images" });
  await box.fill("explain ");
  await page.locator('.composer input[type=file]').setInputFiles([{ name: "one.png", mimeType: "image/png", buffer: Buffer.from(PNG_1X1, "base64") }, { name: "two.png", mimeType: "image/png", buffer: Buffer.from(PNG_1X1, "base64") }]);
  await expect(strip.getByRole("img")).toHaveCount(2);
  await expect(box).toContainText("explain [Image #1] [Image #2]");
  await expect(box.locator(".draft-chip.is-image")).toHaveCount(2);
  await expect(strip.locator(".image-label strong")).toHaveText(["#1", "#2"]);
  // The thumbnail and its tag are one attachment: delete number one and the survivor moves to number one.
  await strip.getByRole("button", { name: "Remove image #1", exact: true }).click();
  await expect(strip.getByRole("img")).toHaveCount(1);
  await expect(strip.locator(".image-label strong")).toHaveText("#1");
  await expect(box).toContainText("explain [Image #1]");
  await expect(box).not.toContainText("[Image #2]");
  // Select to send. A real tagged image goes out with text, not a silent image-only message.
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByTestId("user-prompt").last()).toHaveText("explain [Image #1]");
  await expect(page.locator(".turn-prompt .sent-image").last().locator(".image-label strong")).toHaveText("#1");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  // Once sent, another paste introduces the same tag only when there really is an image beside it.
  await box.fill("fresh image ");
  await page.locator('.composer input[type=file]').setInputFiles({ name: "new.png", mimeType: "image/png", buffer: Buffer.from(PNG_1X1, "base64") });
  await expect(box).toContainText("fresh image [Image #1]");
  await expect(box.locator(".draft-chip.is-image")).toHaveCount(1);
  await box.locator(".draft-chip.is-image").getByRole("button", { name: "Remove Image #1" }).click();
  await expect(strip).toHaveCount(0);
  await expect(box).toHaveText("fresh image ");
});

test("words typed while a pasted image is being prepared stay in the draft", async ({ page }) => {
  // Every picture is measured before it attaches; holding that step stands in for a large screenshot.
  await page.addInitScript(() => {
    const real = window.createImageBitmap.bind(window) as (...args: unknown[]) => Promise<ImageBitmap>;
    const held = window as unknown as { hold?: boolean; release?: () => void };
    window.createImageBitmap = (async (...args: unknown[]) => {
      if (held.hold) await new Promise<void>((resolve) => { const before = held.release; held.release = () => { before?.(); resolve(); }; });
      return real(...args);
    }) as typeof window.createImageBitmap;
  });
  await signInAndOpen(page);
  await openChat(page, "Fake B");
  const box = page.getByRole("textbox", { name: "Message" });
  const strip = page.getByRole("list", { name: "Attached images" });
  const paste = () => page.evaluate((b64) => {
    const data = new DataTransfer();
    data.items.add(new File([Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))], "shot.png", { type: "image/png" }));
    document.querySelector(".composer-input")!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, PNG_1X1);
  await box.click();
  await page.keyboard.type("look");
  await page.evaluate(() => { (window as unknown as { hold: boolean }).hold = true; });
  // Two at once: the second must not undo the first either.
  await paste();
  await paste();
  await page.waitForFunction(() => Boolean((window as unknown as { release?: () => void }).release));
  await page.keyboard.type(" at this");
  await expect(strip).toHaveCount(0);
  await page.evaluate(() => { const held = window as unknown as { hold: boolean; release: () => void }; held.hold = false; held.release(); });
  await expect(strip.getByRole("img")).toHaveCount(2);
  await expect(box).toContainText("look at this [Image #1] [Image #2]");
  // Both are real chips, and the caret is after them.
  await expect(box.locator(".draft-chip.is-image")).toHaveCount(2);
  await page.keyboard.type("please");
  await expect(box).toContainText("[Image #2] please");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByTestId("user-prompt").last()).toHaveText("look at this [Image #1] [Image #2] please");
});

test("images can be pasted, dropped, or picked, then removed or sent with the prompt", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const box = page.getByRole("textbox", { name: "Message" });
  const strip = page.getByRole("list", { name: "Attached images" });
  const fire = (type: "paste" | "drop", selector: string) =>
    page.evaluate(
      ({ type, selector, b64 }) => {
        const dt = new DataTransfer();
        dt.items.add(new File([Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))], "shot.png", { type: "image/png" }));
        const target = document.querySelector(selector) as HTMLElement;
        if (type === "paste") target.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
        else for (const t of ["dragover", "drop"]) target.dispatchEvent(new DragEvent(t, { dataTransfer: dt, bubbles: true, cancelable: true }));
      },
      { type, selector, b64: PNG_1X1 },
    );

  // A screenshot on the clipboard, a dropped file, and one from the picker.
  await fire("paste", ".composer-input");
  await expect(strip.getByRole("img")).toHaveCount(1);
  // Each thumbnail carries its number and size, to refer to it by.
  await expect(strip.locator(".image-label strong")).toHaveText("#1");
  await expect(strip.locator(".image-label span").first()).toHaveText("1×1");
  await page.getByRole("button", { name: "View image #1" }).click();
  const viewer = page.getByRole("dialog", { name: "Image #1" });
  await expect(viewer.getByRole("img", { name: "Image #1, 1×1" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(viewer).toBeHidden();
  await fire("drop", ".composer-card");
  await expect(strip.getByRole("img")).toHaveCount(2);
  await expect(strip.locator(".image-label strong")).toHaveText(["#1", "#2"]);
  // The viewer steps through them with the arrow keys.
  await page.getByRole("button", { name: "View image #1" }).click();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("dialog", { name: "Image #2" })).toContainText("2 of 2");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  await page.locator('.composer input[type="file"]').setInputFiles({ name: "c.png", mimeType: "image/png", buffer: Buffer.from(PNG_1X1, "base64") });
  await expect(strip.getByRole("img")).toHaveCount(3);
  await strip.getByRole("button", { name: "Remove image #3" }).click();
  await strip.getByRole("button", { name: "Remove image #2" }).click();
  await expect(strip.getByRole("img")).toHaveCount(1);
  await expect(box).toHaveAttribute("aria-placeholder", "Say what to do with the image…");
  await expect.poll(async () => {
    const thumbnailBox = (await strip.boundingBox())!;
    const promptBox = (await box.boundingBox())!;
    const sendBox = (await page.getByRole("button", { name: "Send", exact: true }).boundingBox())!;
    return thumbnailBox.y + thumbnailBox.height <= promptBox.y && promptBox.y + promptBox.height <= sendBox.y;
  }).toBe(true);

  // A text-only model's image chip says the agent gets a readable file instead.
  const pick = async (query: string) => {
    const id = page.url().split("#chat=")[1];
    await page.getByTestId("model-picker").click();
    await page.getByRole("combobox", { name: "Search models" }).fill(query);
    await page.getByRole("option", { name: query === "glm" ? /GLM-5\.3-Flash/ : /Fake Echo/ }).click();
    const model = query === "glm" ? "zeta/glm-5.3-flash" : "fake/echo";
    await expect.poll(async () => (await (await page.request.get(`/api/chats/${id}`)).json() as { config: { model: string } }).config.model).toBe(model);
  };
  await pick("glm");
  const image = page.getByRole("button", { name: "View image #1", exact: true });
  await expect(image).toHaveAttribute("title", "Sent as a file: this model can't see images");
  await expect(page.getByRole("status").filter({ hasText: "Sent as a file: this model can't see images" })).toBeVisible();
  await sendAndWait(page, "read this screenshot as a file");
  const snapshot = await (await page.request.get(`/api/chats/${page.url().split("#chat=")[1]}`)).json() as { items: Array<{ kind: string; text?: string; imageCount?: number }>; status: string };
  const pathOnly = snapshot.items.find((item) => item.kind === "user" && item.text?.includes("read this screenshot as a file"));
  // The server's own temp folder, which TMPDIR can move off /tmp.
  expect(pathOnly?.text).toMatch(/\[Image is saved as \/\S*\/awui-pastes\//);
  expect(pathOnly?.imageCount).toBeUndefined();
  // Selecting Fake Echo restores inline input on this same chat.
  await pick("fake echo");
  await page.locator('.composer input[type="file"]').setInputFiles({ name: "vision.png", mimeType: "image/png", buffer: Buffer.from(PNG_1X1, "base64") });
  await expect(page.getByRole("status").filter({ hasText: "Sent as a file: this model can't see images" })).toHaveCount(0);
  // An image needs words to go with it; then both are sent.
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeDisabled();
  await sendAndWait(page, "what is in this screenshot?");
  await expect(strip).toHaveCount(0);
  // The final turn opens with its inline image once the fake session says it settled.
  const sent = page.getByTestId("turn").filter({ has: page.getByTestId("user-prompt").filter({ hasText: "what is in this screenshot?" }) }).last().getByRole("list", { name: "Images" });
  const loaded = (list: typeof sent) => list.getByRole("img", { name: "Image #1" }).evaluate((img: HTMLImageElement) => img.complete && img.naturalWidth > 0);
  await expect(sent).toBeVisible();
  await expect.poll(() => loaded(sent)).toBe(true);
  await expect(sent.locator(".image-label strong")).toHaveText("#1");
  await expect(sent.locator(".image-label span")).toHaveText("1×1");
  await sent.getByRole("button", { name: "View image #1" }).click();
  await expect(page.getByRole("dialog", { name: "Image #1" })).toContainText("1×1");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  // After a reload it comes back from the session.
  await page.reload();
  const again = page.getByTestId("turn").last().getByRole("list", { name: "Images" });
  await expect.poll(() => loaded(again)).toBe(true);
});

test("a window is captured straight into the composer, and a refusal is one line", async ({ page }) => {
  // The real picker would hang the test: a canvas stream stands in for the screen.
  await page.addInitScript(() => {
    Object.defineProperty(navigator.mediaDevices, "getDisplayMedia", {
      configurable: true,
      value: async () => {
        const canvas = document.createElement("canvas");
        canvas.width = 32;
        canvas.height = 18;
        const context = canvas.getContext("2d") as CanvasRenderingContext2D;
        context.fillStyle = "#7daea3";
        context.fillRect(0, 0, 32, 18);
        return canvas.captureStream(5);
      },
    });
  });
  await signInAndOpen(page);
  await openChat(page);
  const strip = page.getByRole("list", { name: "Attached images" });
  const box = page.getByRole("textbox", { name: "Message" });
  await page.getByRole("button", { name: "Capture a screenshot" }).click();
  await expect(strip.getByRole("img")).toHaveCount(1);
  await expect(strip.locator(".image-label strong")).toHaveText("#1");
  await expect(strip.locator(".image-label span")).toHaveText("32×18");
  await expect(box).toHaveAttribute("aria-placeholder", "Say what to do with the image…");

  // A capture that fails says why; closing the picker leaves no note at all.
  await page.evaluate(() => {
    Object.defineProperty(navigator.mediaDevices, "getDisplayMedia", {
      configurable: true,
      value: async () => {
        throw new DOMException("Could not start video source", "NotReadableError");
      },
    });
  });
  await page.getByRole("button", { name: "Capture a screenshot" }).click();
  await expect(page.locator(".composer-note", { hasText: "Could not start video source" })).toBeVisible();
  await page.evaluate(() => {
    Object.defineProperty(navigator.mediaDevices, "getDisplayMedia", {
      configurable: true,
      value: async () => {
        throw new DOMException("closed", "NotAllowedError");
      },
    });
  });
  await page.getByRole("button", { name: "Capture a screenshot" }).click();
  await expect(page.locator(".composer-note")).toHaveCount(0);
  await expect(strip.getByRole("img")).toHaveCount(1);
});

test("the capture button stays out of a browser that cannot capture", async ({ page }) => {
  await page.addInitScript(() => {
    if (navigator.mediaDevices) Object.defineProperty(navigator.mediaDevices, "getDisplayMedia", { configurable: true, value: undefined });
  });
  await signInAndOpen(page);
  await openChat(page);
  await expect(page.getByRole("button", { name: "Capture a screenshot" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Attach images" })).toBeVisible();
});

test("buttons show a Material ripple from the press point; reduced motion turns it off", async ({ page }) => {
  await signInAndOpen(page);
  const btn = page.getByRole("button", { name: "Settings", exact: true });
  const box = (await btn.boundingBox()) as { x: number; y: number; width: number; height: number };
  const px = box.x + 6;
  const py = box.y + box.height / 2;
  await page.mouse.move(px, py);
  await page.mouse.down();
  const ink = btn.locator(".ripple");
  await expect(ink).toHaveCount(1);
  const inkBox = (await ink.boundingBox()) as { x: number; y: number; width: number; height: number };
  expect(Math.abs(inkBox.x + inkBox.width / 2 - px)).toBeLessThan(3);
  expect(Math.abs(inkBox.y + inkBox.height / 2 - py)).toBeLessThan(3);
  await expect(btn).toHaveAccessibleName("Settings");
  await page.mouse.up();
  await expect(ink).toHaveCount(0, { timeout: 3000 });
  await btn.focus();
  // Capture insertion at the event boundary, before the destination opens.
  const keyboardRipple = btn.evaluate((element) => new Promise<number>((resolve) => {
    const observer = new MutationObserver(() => {
      const count = element.querySelectorAll(".ripple").length;
      if (count > 0) { resolve(count); observer.disconnect(); }
    });
    observer.observe(element, { childList: true });
    element.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    setTimeout(() => { observer.disconnect(); resolve(0); }, 1000);
  }));
  expect(await keyboardRipple).toBe(1);
  await expect(ink).toHaveCount(1);
  await expect(ink).toHaveCount(0, { timeout: 3000 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.mouse.down();
  await page.mouse.up();
  await expect(ink).toHaveCount(0);
  expect(await btn.locator(".ripple").count()).toBe(0);
});

test("a button that re-renders on its own click keeps its ripple inside it", async ({ page }) => {
  await signInAndOpen(page);
  await showSidebar(page);
  await page.getByRole("button", { name: /^Usage/ }).first().click();
  // Choosing a range re-renders its button (is-on) while the ink is still fading: the clip must survive that.
  const btn = page.getByRole("dialog", { name: "Usage" }).getByRole("button", { name: "90 days" });
  await expect(btn).toBeVisible();
  await btn.click();
  const clip = btn.locator(".ripple-clip");
  await expect(clip).toHaveCount(1);
  expect(await clip.evaluate((el) => getComputedStyle(el).overflow)).toBe("hidden");
  const [inner, outer] = [await clip.boundingBox(), await btn.boundingBox()];
  expect(Math.abs(inner!.width - outer!.width)).toBeLessThan(1);
  expect(Math.abs(inner!.height - outer!.height)).toBeLessThan(1);
  await expect(clip).toHaveCount(0, { timeout: 3000 });
});

test("a quick click on a wide row keeps its ink until the sweep has crossed the row", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "widethought");
  const card = page.locator(".process-card").last();
  const toggle = card.getByTestId("process-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  const head = card.getByTestId("thought-row").first().locator(".drow-head").first();
  await expect(head).toBeVisible();
  // Let the card's unfurl settle, or the row is still moving when it is measured and pressed.
  await expect(card.locator(":scope > .collapse.is-unfurl.is-settled")).toHaveCount(1);
  const box = (await head.boundingBox())!;
  expect(box.width, "the row is wide enough that the ink has far to go").toBeGreaterThan(600);
  // Press at the near end and let go at once, then watch the ink in the page until it starts to fade. A small button's ink
  // goes after 220 ms; a row this wide must keep it until its sweep has crossed (a lower bound only, so a loaded machine
  // that notices the fade late cannot fail it).
  await page.mouse.move(box.x + 40, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.up();
  const heldMs = await head.evaluate(
    (el) =>
      new Promise<number>((resolve) => {
        const tick = () => {
          const ink = el.querySelector<HTMLElement>(".ripple");
          if (!ink) return resolve(-1);
          if (ink.classList.contains("is-out")) return resolve(performance.now() - Number(ink.dataset.born));
          requestAnimationFrame(tick);
        };
        tick();
      }),
  );
  expect(heldMs, "the ink fades only after the sweep has crossed the row").toBeGreaterThanOrEqual(320);
  await expect(head.locator(".ripple-clip")).toHaveCount(0, { timeout: 3000 });
});

test("a thought row's hover wash spans the card like a call's, with its glyph on the call's column", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "widethought");
  const card = page.locator(".process-card").last();
  const toggle = card.getByTestId("process-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  await expect(card.locator(":scope > .collapse.is-unfurl.is-settled")).toHaveCount(1);
  const head = card.getByTestId("thought-row").first().locator(".drow-head").first();
  const call = card.locator(".tool-head").first();
  await expect(head).toBeVisible();
  // The dot between the title and the preview sits close to both, not in a wide hole.
  const [title, dot, summary] = await Promise.all([head.locator(".drow-title").boundingBox(), head.locator(".dot").boundingBox(), head.locator(".drow-summary").boundingBox()]);
  expect(dot!.x - (title!.x + title!.width), "the dot is near the title").toBeLessThanOrEqual(7);
  expect(summary!.x - (dot!.x + dot!.width), "and near the preview").toBeLessThanOrEqual(7);
  await head.hover();
  const [row, outer, thoughtGlyph, callGlyph] = await Promise.all([
    head.boundingBox(),
    card.boundingBox(),
    head.locator(".drow-lead").boundingBox(),
    call.locator(".kind-chip, .tool-icon, svg").first().boundingBox(),
  ]);
  expect(Math.abs(row!.x - outer!.x), "the wash starts at the card's left edge").toBeLessThan(3);
  expect(Math.abs(row!.x + row!.width - (outer!.x + outer!.width)), "and ends at its right edge").toBeLessThan(3);
  expect(Math.abs(thoughtGlyph!.x + thoughtGlyph!.width / 2 - (callGlyph!.x + callGlyph!.width / 2)), "the glyph keeps the calls' column").toBeLessThan(2);
});

test("an opened thought's prose fills the row, not a narrow measure", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "widethought");
  const card = page.locator(".process-card").last();
  const toggle = card.getByTestId("process-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  const thought = card.getByTestId("thought-row").first();
  await thought.locator(".drow-head").first().click();
  const body = thought.locator(".thought-body");
  await expect(body).toBeVisible();
  const [list, whole] = [await body.locator("ol > li").first().boundingBox(), await body.boundingBox()];
  expect(whole!.width, "the column is wide enough that a narrow measure would show").toBeGreaterThan(700);
  expect(list!.width, "the list item spans the thought's width").toBeGreaterThan(whole!.width - 40);
  // Opening a row must not make its words a size larger than the folded row's preview.
  const size = (l: ReturnType<typeof page.locator>) => l.evaluate((el) => getComputedStyle(el).fontSize);
  expect(await size(body.locator("ol > li").first())).toBe(await size(thought.locator(".drow-head").first()));
});

test("opening a thought expands its folded line down into the paragraph, on the spring, under a soft edge", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "widethought");
  const card = page.locator(".process-card").last();
  const toggle = card.getByTestId("process-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  await expect(card.locator(":scope > .collapse.is-unfurl.is-settled")).toHaveCount(1);
  const thought = card.getByTestId("thought-row").first();
  await expect(thought.locator(".drow-summary")).toBeVisible();
  // Press the row in the page and sample every frame: the edge's height, and where the words' first glyph is drawn.
  const { preview, frames } = await thought.evaluate(
    (row) =>
      new Promise<{ preview: { x: number; y: number }; frames: Array<{ edge: number; x: number; y: number; mask: string; gliding: boolean }> }>((resolve) => {
        const glyph = (root: Element | null) => {
          if (!root) return null;
          const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
          for (let node = walk.nextNode(); node; node = walk.nextNode()) {
            const at = (node.textContent ?? "").search(/\S/);
            if (at < 0) continue;
            const range = document.createRange();
            range.setStart(node, at);
            range.setEnd(node, at + 1);
            const box = range.getBoundingClientRect();
            return { x: box.left, y: box.top };
          }
          return null;
        };
        // Heights are read against the row's own head, not the viewport: a short thread sits on the dock, so a row that
        // opens there moves the rows above it up while its own words come down.
        const head = row.querySelector<HTMLElement>(".drow-head")!;
        const local = (at: { x: number; y: number }) => ({ x: at.x, y: at.y - head.getBoundingClientRect().top });
        const preview = local(glyph(row.querySelector(".drow-summary"))!);
        const frames: Array<{ edge: number; x: number; y: number; mask: string; gliding: boolean }> = [];
        head.click();
        const tick = () => {
          const fold = row.querySelector<HTMLElement>(".collapse");
          const found = glyph(row.querySelector(".thought-body"));
          const at = found ? local(found) : null;
          if (fold && at) frames.push({ edge: fold.getBoundingClientRect().height, ...at, mask: getComputedStyle(fold).maskImage, gliding: fold.classList.contains("is-from") });
          if (frames.length > 5 && fold?.classList.contains("is-settled")) return resolve({ preview, frames });
          if (frames.length > 200) return resolve({ preview, frames });
          requestAnimationFrame(tick);
        };
        tick();
      }),
  );
  const growing = frames.filter((f) => f.edge > 1);
  expect(growing.length, "the edge is seen on the way down").toBeGreaterThan(3);
  const last = frames[frames.length - 1]!;
  expect(growing[0]!.edge, "it starts below the body's height").toBeLessThan(last.edge - 20);
  expect(Math.max(...growing.map((f) => f.edge)), "the spring runs a little past the body, then settles back").toBeGreaterThan(last.edge + 0.5);
  // The words start where the folded line drew them and travel down into the paragraph's place.
  // (The first frame sampled is a frame into the spring, so it is nearer the preview than the paragraph, not on it.)
  const first = frames.find((f) => f.gliding)!;
  expect(first, "the line glides").toBeTruthy();
  expect(Math.abs(first.x - preview.x), "the first line starts at the preview's words").toBeLessThan(Math.abs(first.x - last.x));
  expect(Math.abs(first.y - preview.y), "on the preview's line").toBeLessThan(Math.abs(first.y - last.y));
  expect(last.y, "and comes down into the body").toBeGreaterThan(first.y + 10);
  expect(last.x, "under the row's title").toBeLessThan(first.x - 20);
  expect(growing.some((f) => f.mask !== "none"), "the edge is soft while it moves").toBe(true);
  expect(last.mask, "the soft edge is gone once it has landed").toBe("none");

  // Furling back runs it in reverse: the first line travels up into the preview's place, the preview hidden meanwhile,
  // and the preview shows where the line landed once the body has gone.
  const back = await thought.evaluate(
    (row) =>
      new Promise<{ ys: number[]; hiddenWhileGliding: boolean; landed: { x: number; y: number } | null; preview: { x: number; y: number } | null }>((resolve) => {
        const glyph = (root: Element | null) => {
          if (!root) return null;
          const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
          for (let node = walk.nextNode(); node; node = walk.nextNode()) {
            const at = (node.textContent ?? "").search(/\S/);
            if (at < 0) continue;
            const range = document.createRange();
            range.setStart(node, at);
            range.setEnd(node, at + 1);
            const box = range.getBoundingClientRect();
            return { x: box.left, y: box.top };
          }
          return null;
        };
        const ys: number[] = [];
        let hiddenWhileGliding = true;
        let landed: { x: number; y: number } | null = null;
        // Against the row's head, as on the way down: the rows above move while a short thread's row shuts.
        const head = row.querySelector<HTMLElement>(".drow-head")!;
        const local = (at: { x: number; y: number } | null) => (at ? { x: at.x, y: at.y - head.getBoundingClientRect().top } : null);
        head.click();
        const tick = () => {
          const fold = row.querySelector<HTMLElement>(".collapse");
          if (!fold) return resolve({ ys, hiddenWhileGliding, landed, preview: local(glyph(row.querySelector(".drow-summary"))) });
          const at = local(glyph(row.querySelector(".thought-body")));
          if (at && fold.classList.contains("is-from")) {
            ys.push(at.y);
            landed = at;
            const summary = row.querySelector<HTMLElement>(".drow-summary");
            if (summary && getComputedStyle(summary).opacity !== "0") hiddenWhileGliding = false;
          }
          if (ys.length > 200) return resolve({ ys, hiddenWhileGliding, landed, preview: null });
          requestAnimationFrame(tick);
        };
        tick();
      }),
  );
  expect(back.ys.length, "the line is seen furling back").toBeGreaterThan(3);
  expect(back.ys[back.ys.length - 1]!, "it travels up").toBeLessThan(back.ys[0]! - 10);
  expect(back.hiddenWhileGliding, "the preview waits while the line travels").toBe(true);
  expect(Math.abs(back.landed!.x - back.preview!.x), "the line lands on the preview's words").toBeLessThan(2);
  expect(Math.abs(back.landed!.y - back.preview!.y)).toBeLessThan(2);
});

test("a thought's folded preview draws its inline code as the body's chips, so the line keeps its look as it opens", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "codethought");
  const card = page.locator(".process-card").last();
  const toggle = card.getByTestId("process-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  const thought = card.getByTestId("thought-row").first();
  if ((await thought.locator(".drow-head").getAttribute("aria-expanded")) === "true") {
    await thought.locator(".drow-head").click();
  }
  const chip = thought.locator(".drow-summary code").first();
  await expect(chip).toBeVisible();
  await expect(thought.locator(".drow-head")).toHaveAttribute("aria-expanded", "false");
  await expect(chip).toHaveText("nixpkgs-master.url = ...");
  // No backtick is left over as a bare character.
  await expect(thought.locator(".drow-summary")).not.toContainText("`");
  const look = (l: ReturnType<typeof page.locator>) =>
    l.evaluate((el) => {
      const s = getComputedStyle(el);
      return { font: s.fontFamily, size: s.fontSize, pad: s.padding, border: s.border, radius: s.borderRadius, bg: s.backgroundColor, width: Math.round(el.getBoundingClientRect().width) };
    });
  const folded = await look(chip);
  await thought.locator(".drow-head").first().click();
  await expect(thought.locator(".collapse.is-settled")).toHaveCount(1);
  expect(await look(thought.locator(".thought-body code").first())).toEqual(folded);
});

test("the sidebar collapses and expands from its header, and stays that way", async ({ page }) => {
  await signInAndOpen(page);
  const sidebar = page.locator(".sidebar");
  await page.getByRole("button", { name: "Collapse sidebar" }).click();
  await expect(sidebar).toBeHidden();
  await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeFocused();
  const mainLeft = () => page.locator(".main").evaluate((el) => el.getBoundingClientRect().left);
  // Wide enough for the 44 px rail (the narrower hide is the next test).
  await expect(page.locator(".sidebar-rail")).toBeVisible();
  await expect.poll(mainLeft).toBeCloseTo(44, 0);
  await page.reload();
  await expect(page.locator(".chat-header")).toBeVisible();
  await expect(sidebar).toBeHidden();
  await page.getByRole("button", { name: "Expand sidebar" }).click();
  await expect(sidebar).toBeVisible();
  await expect(page.getByRole("button", { name: "Expand sidebar" })).toHaveCount(0);
  await expect.poll(mainLeft).toBeGreaterThan(200);
  // Phones keep the drawer: no collapse toggle there.
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.getByRole("button", { name: "Collapse sidebar" })).toBeHidden();
});

test("narrow windows fold the sidebar away, and a sidebar collapsed by hand stays collapsed", async ({ page }) => {
  await page.setViewportSize({ width: 1360, height: 860 });
  await signInAndOpen(page);
  const sidebar = page.locator(".sidebar");
  const expand = page.getByRole("button", { name: "Expand sidebar" });
  await expect(sidebar).toBeVisible();
  // A vertical monitor or a tiled half screen.
  await page.setViewportSize({ width: 1080, height: 1800 });
  await expect(sidebar).toBeHidden();
  // Reopened by hand, it stays open in the narrow window, until the width crosses back and forth.
  await expand.click();
  await expect(sidebar).toBeVisible();
  await page.setViewportSize({ width: 1360, height: 860 });
  await expect(sidebar).toBeVisible();
  await page.setViewportSize({ width: 980, height: 1060 });
  await expect(sidebar).toBeHidden();
  // Collapsed with the button: resizing does nothing.
  await expand.click();
  await page.getByRole("button", { name: "Collapse sidebar" }).click();
  await page.setViewportSize({ width: 1360, height: 860 });
  await expect(sidebar).toBeHidden();
  await page.setViewportSize({ width: 1080, height: 1800 });
  await expect(sidebar).toBeHidden();
});

test("the sidebar is resizable by drag and keyboard, and remembers its width", async ({ page }) => {
  await page.goto("/");
  const sidebar = page.locator(".sidebar");
  const handle = page.getByRole("separator", { name: "Resize sidebar" });
  const width = async () => (await sidebar.boundingBox())?.width ?? 0;
  expect(Math.round(await width())).toBe(292);
  const box = (await handle.boundingBox()) as { x: number; y: number; width: number; height: number };
  await page.mouse.move(box.x + box.width / 2, box.y + 200);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 120, box.y + 200, { steps: 6 });
  await page.mouse.up();
  expect(Math.round(await width())).toBe(412);
  await page.reload();
  expect(Math.round(await width())).toBe(412);
  await handle.focus();
  await page.keyboard.press("ArrowLeft");
  expect(Math.round(await width())).toBe(396);
  await page.keyboard.press("Home");
  expect(Math.round(await width())).toBe(236);
  // Dragging far past the limit clamps instead of swallowing the chat.
  const b2 = (await handle.boundingBox()) as { x: number; y: number; width: number; height: number };
  await page.mouse.move(b2.x + 3, b2.y + 200);
  await page.mouse.down();
  await page.mouse.move(b2.x + 1200, b2.y + 200, { steps: 4 });
  await page.mouse.up();
  expect(Math.round(await width())).toBe(560);
  await handle.dblclick();
  expect(Math.round(await width())).toBe(292);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(handle).toBeHidden();
});

test("dragging the sidebar's edge restyles the frame, not everything inside it", async ({ page, browser }) => {
  await page.goto("/");
  const box = (await page.getByRole("separator", { name: "Resize sidebar" }).boundingBox()) as { x: number; y: number; width: number };
  // Far more elements than a drag itself touches, as a long chat has: an inherited width reaches every one.
  await page.locator(".main").evaluate((main) => {
    const many = document.createElement("div");
    many.style.cssText = "height: 0; overflow: hidden";
    many.innerHTML = "<p>row</p>".repeat(3000);
    main.append(many);
  });
  const x = box.x + box.width / 2;
  await page.mouse.move(x, box.y + 200);
  await page.mouse.down();
  await page.mouse.move(x + 20, box.y + 200);
  await browser.startTracing(page, { categories: ["devtools.timeline"] });
  for (let i = 1; i <= 5; i++) {
    await page.mouse.move(x + 20 + i * 10, box.y + 200);
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  }
  const trace = JSON.parse((await browser.stopTracing()).toString()) as { traceEvents: { name: string; args?: { elementCount?: number } }[] };
  await page.mouse.up();
  const restyled = trace.traceEvents.filter((event) => event.name === "UpdateLayoutTree").map((event) => event.args?.elementCount ?? 0);
  expect(restyled.length, "the drag was traced").toBeGreaterThan(0);
  expect(Math.max(...restyled)).toBeLessThan(1000);
});

test("the model picker keeps its search and Current line intact when the list overflows", async ({ page }) => {
  // A short window forces the list to scroll inside the minimum-height popover.
  await page.setViewportSize({ width: 1360, height: 420 });
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("model-picker").click();
  const dialog = page.getByRole("dialog", { name: "Choose a model" });
  await expect(dialog).toBeVisible();
  const clipped = await dialog.evaluate((el) => {
    const parts = [".model-search", ".model-now"].map((sel) => el.querySelector(sel) as HTMLElement);
    const list = el.querySelector(".model-list") as HTMLElement;
    return {
      parts: parts.map((p) => ({ clipped: p.scrollHeight > p.clientHeight + 1, height: p.getBoundingClientRect().height })),
      listScrolls: list.scrollHeight > list.clientHeight,
    };
  });
  expect(clipped.listScrolls).toBe(true);
  for (const part of clipped.parts) {
    expect(part.clipped).toBe(false);
    expect(part.height).toBeGreaterThan(24);
  }
  await expect(dialog.locator(".model-current")).toBeInViewport({ ratio: 1 });
});

test("an extension's message (a memory recall) shows as a labelled row, not its raw envelope", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "recall what you know");
  await page.getByTestId("process-toggle").last().click();
  const row = page.getByTestId("extension-message").last();
  // Closed, it is just its label; the text is one click away, without the envelope.
  await expect(row).toHaveText("Memory");
  await expect(page.getByText("<memory>")).toHaveCount(0);
  // It sits in the card's gutter: its icon lines up with every other row's, not at the card's edge.
  const centres = await page.locator(".process-card").filter({ has: row }).evaluate((card) =>
    [...card.querySelectorAll(".process-body .drow-lead, .process-body .kind-chip")].map((n) => {
      const box = n.getBoundingClientRect();
      return Math.round(box.left + box.width / 2);
    }),
  );
  expect(centres.length).toBeGreaterThan(1);
  expect(new Set(centres).size).toBe(1);
  await row.getByRole("button").first().click();
  await expect(row).toContainText("Your memory book: notes about the user.");
  // Its text is Markdown: the line is a list item, not a hyphen in preformatted text.
  await expect(row.getByRole("listitem")).toHaveText("prefers tabs over spaces");
});

test("a MoA reference's advice opens as formatted Markdown under its model", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "moaref please");
  await page.getByTestId("process-toggle").last().click();
  const first = page.getByTestId("extension-message").filter({ hasText: "MoA · opencode-go:glm-5.3-flash" });
  await expect(first).toContainText("opencode-go:glm-5.3-flash (1/2)");
  await first.locator(".drow-head").click();
  // The advice is the model's Markdown, not its source: a heading and inline code render.
  await expect(first.locator(".notice-markdown h2")).toHaveText("Advice one");
  await expect(first.locator(".notice-markdown code")).toHaveText("cache");
  const second = page.getByTestId("extension-message").filter({ hasText: "deepseek-v4.1-flash" });
  await second.locator(".drow-head").click();
  await expect(second.locator(".notice-markdown li")).toHaveText(["fast", "cheap"]);
});

test("subagents show live, then their answers, and open their own transcripts", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "run long subagents please");
  // Seen working, the delegation is open: one agent running, the other queued.
  const row = page.locator('[data-testid="tool-row"][data-tool="subagent"]');
  await expect(row.locator(".run-status.is-running")).toHaveCount(1);
  // The running agent's latest command, whichever of the two runs when this looks (the scout first, then the worker).
  await expect(row.locator(".run-activity")).toContainText(/bash (rg -n listen src|sed -n 1,40p src\/server\.ts)/);
  // The job strip above the composer mirrors the run, and leaves when it settles.
  await openIsland(page, "Activity");
  await expect(page.getByTestId("job-progress")).toContainText(/1 running agent(?!s)/);
  await expect(page.locator(".answer-actions")).toBeVisible({ timeout: 20000 });
  await expect(page.getByTestId("job-progress")).toHaveCount(0);
  await openFold(page);
  // Settled, it opens like any other row (one call is its own card, which may have stayed open from the run).
  const head = row.getByRole("button").first();
  if ((await head.getAttribute("aria-expanded")) !== "true") await head.click();
  await expect(row.locator(".runs")).toBeVisible();
  await expect(row.locator(".tool-sentence")).toHaveText("Ran 2 agents: scout, worker");
  await expect(row.locator(".tool-card-meta")).toHaveText("2/2 done");
  await expect(row.locator(".run-agent")).toHaveText(["scout", "worker"]);
  await row.locator(".run-head").first().click();
  await expect(row.locator(".run-brief")).toContainText("Find where the server starts listening.");
  await expect(row.locator(".run-output")).toContainText("src/server.ts:13");
  await expect(row.locator(".run-output")).toHaveCSS("border-top-width", "0px");
  await expect(row.locator(".run-output")).toHaveCSS("padding-left", "15px");
  await expect(row.getByRole("heading", { name: "Answer", exact: true })).toHaveCSS("font-size", "10px");
  await row.getByRole("button", { name: "Open transcript" }).click();
  const panel = page.getByRole("dialog", { name: "Transcript of 0" });
  await expect(panel.locator(".run-panel-brief")).toContainText("Task: Find where the server starts listening.");
  await expect(panel.getByTestId("tool-row")).toHaveAttribute("data-tool", "bash");
  await expect(panel.locator(".run-panel-text")).toContainText("calls listen(port, host)");
  await page.keyboard.press("Escape");
  await expect(panel).toBeHidden();
});

test("an eval call's spawned agents are its card's runs", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "spawn two with evalagents");
  // The call is a code run, yet the agents it started are its rows, live and open.
  const row = page.locator('[data-testid="tool-row"][data-tool="eval"]');
  await expect(row.locator(".run-status.is-running")).toHaveCount(2);
  await expect(row.locator(".tool-sentence")).toHaveText("Running 2 agents: task");
  await openIsland(page, "Activity");
  await expect(page.getByTestId("job-progress")).toContainText(/2 running agents/);
  await expect(page.locator(".answer-actions")).toBeVisible({ timeout: 20000 });
  await openFold(page);
  const head = row.getByRole("button").first();
  if ((await head.getAttribute("aria-expanded")) !== "true") await head.click();
  await expect(row.locator(".tool-sentence")).toHaveText("Ran 2 agents: task");
  await expect(row.locator(".tool-card-meta")).toHaveText("2/2 done");
  await expect(row.locator(".run-name")).toHaveText(["probe-one", "probe-two"]);
  await row.locator(".run-head").first().click();
  // The answer comes from the eval agent's own `yield`.
  await expect(row.locator(".run-output")).toContainText('"ONE"');
});

test("a chat's link opens it in its own project, in a browser that never chose one", async ({ page, browser }) => {
  await signInAndOpen(page, "beta");
  await newChat(page);
  await sendAndWait(page, "hello from beta");
  const hash = await page.evaluate(() => window.location.hash);
  expect(hash).toMatch(/^#chat=/);
  // A fresh browser (no remembered project), as when following the link atui or awui tern print on quitting.
  const context = await browser.newContext();
  const fresh = await context.newPage();
  await fresh.goto(`/${hash}`);
  await expect(fresh.getByTestId("answer").last()).toContainText("Echo: hello from beta");
  await showSidebar(fresh);
  // The list is the flat one, so the row's tag says which project the chat is out of.
  await expect(fresh.locator(".session-item", { hasText: "hello from beta" }).locator(".session-sub")).toContainText("beta");
  await context.close();
});

test("a tool's full output opens in its own sheet, with Copy", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // An output longer than its row shows: a short one is all there already, with no button for more.
  await sendAndWait(page, "hello big");
  await openFold(page);
  // A tool row's body (and its button) shows once that row is opened; take the first with output.
  const rows = page.getByTestId("tool-row");
  const count = await rows.count();
  let opened = false;
  for (let i = 0; i < count && !opened; i++) {
    const row = rows.nth(i);
    await row.getByRole("button").first().click();
    const button = row.getByRole("button", { name: "Full output" });
    if ((await button.count()) > 0) {
      await button.click();
      opened = true;
    }
  }
  expect(opened).toBe(true);
  const sheet = page.getByRole("dialog", { name: /^Output · / });
  await expect(sheet).toBeVisible();
  await expect(sheet.locator(".output-body")).not.toBeEmpty();
  await expect(sheet.getByRole("button", { name: "Copy" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(sheet).toBeHidden();
});

test("a sticky bar names the prompt once it has scrolled off, and goes back to it", async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 700 });
  await signInAndOpen(page);
  await newChat(page);
  // "slow" makes a long answer, so the chat ends with the prompt far above the view.
  await sendAndWait(page, "slow sticky walrus");
  const bar = page.getByRole("button", { name: /^Back to prompt #1: slow sticky walrus/ });
  await expect(bar).toBeVisible();
  await expect(bar).toContainText("#1");
  await expect(bar).toContainText("slow sticky walrus");
  await expect(prompts(page).first()).not.toBeInViewport();
  // It overlays the top of the conversation: it takes no room from the thread.
  const conversation = page.locator(".conversation");
  const [barBox, viewBox] = [await bar.boundingBox(), await conversation.boundingBox()];
  expect(barBox!.y).toBeCloseTo(viewBox!.y, 0);
  expect(barBox!.height).toBeLessThanOrEqual(32);
  // Find owns the top corner while it is open.
  await assertSolidStickyPrompt(page);
  await page.locator(".chat-header h1").click();
  await page.keyboard.press("Control+KeyF");
  await expect(page.getByRole("searchbox", { name: "Find in chat" })).toBeFocused();
  await expect(bar).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("searchbox", { name: "Find in chat" })).toBeHidden();
  await expect(bar).toBeVisible();
  // Click: back at the prompt, and the bar is gone.
  await bar.click();
  await expect(prompts(page).first()).toBeInViewport();
  await expect(bar).toBeHidden();
  // Down into the answer again: it returns. A second turn is named #2 once its own prompt scrolls off.
  await page.locator(".conversation").evaluate((el) => (el.scrollTop = el.scrollHeight));
  await expect(bar).toBeVisible();
  await sendAndWait(page, "slow sticky wombat");
  await expect(page.getByRole("button", { name: /^Back to prompt #2: slow sticky wombat/ })).toBeVisible();
});

test("the sticky bar goes back at once under reduced motion, and from the keyboard", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 1200, height: 700 });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "slow sticky reading");
  const bar = page.getByRole("button", { name: /^Back to prompt #1:/ });
  await expect(bar).toBeVisible();
  await assertSolidStickyPrompt(page);
  await bar.focus();
  await page.keyboard.press("Enter");
  await expect(prompts(page).first()).toBeInViewport();
  await expect(bar).toBeHidden();
});

test("Copy turn as Markdown puts the prompt, a line per tool call, and the answer on the clipboard", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "please edit the app");
  const turn = page.getByTestId("turn").last();
  await turn.getByRole("button", { name: "Copy turn as Markdown" }).click();
  // The button says so, briefly, as the reply's Copy does.
  await expect(turn.getByRole("button", { name: "Turn copied" })).toBeVisible();
  const md = () => page.evaluate(() => navigator.clipboard.readText());
  await expect.poll(md).toContain("## Prompt\n\nplease edit the app");
  const text = await md();
  expect(text).toContain("## Work");
  expect(text).toMatch(/^- \*\*Edit\*\* `src\/app\.ts` \(\+1 −1\)$/m);
  expect(text).toContain("## Answer");
  // Only the one-line summaries: the edit's diff and output are not in it.
  expect(text).not.toContain("Edited src/app.ts");
});

test("each stretch of a turn's work opens on its own", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // Work, a reply, then more work: two folds in one turn (each of more than one call, so each has its header).
  await sendAndWait(page, "showcase interleaved ticking");
  const folds = page.getByTestId("process-toggle");
  await expect(folds).toHaveCount(2);
  await expect(folds.nth(0)).toHaveAttribute("aria-expanded", "false");
  await expect(folds.nth(1)).toHaveAttribute("aria-expanded", "false");
  await folds.nth(0).click();
  await expect(folds.nth(0)).toHaveAttribute("aria-expanded", "true");
  await expect(folds.nth(1)).toHaveAttribute("aria-expanded", "false");
  await folds.nth(1).click();
  await folds.nth(0).click();
  await expect(folds.nth(0)).toHaveAttribute("aria-expanded", "false");
  await expect(folds.nth(1)).toHaveAttribute("aria-expanded", "true");
});

test("a thought reads itself out while it streams, then folds to one line when the tool call starts", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slowthought please");
  // The answer has a thought row of its own later; pin this one by its text (up to the bold word: while the
  // body is open it shows the markers, and the folded summary strips them).
  const thought = page.getByTestId("thought-row").filter({ hasText: "Looking for the card's" });
  const head = thought.locator(".drow-head");
  // Streaming: it is open by itself, so its text is readable as it arrives.
  await expect(head).toHaveAttribute("aria-expanded", "true");
  await expect(thought.locator(".thought-body")).toBeVisible();
  // The command starts: the row folds back to its first line, without a click.
  await expect(head).toHaveAttribute("aria-expanded", "false", { timeout: 20_000 });
  await expect(thought).toContainText("Looking for the card's model");
  // The summary previews the words, not the Markdown: the bold markers are taken out of that line only.
  const summary = thought.locator(".drow-summary");
  await expect(summary).toHaveText("Looking for the card's model, then its driver, before running the command.");
  await expect(thought.locator(".thought-body")).toBeHidden();
  // Once it is past, a click still opens it for reading.
  await head.click();
  await expect(thought.locator(".thought-body")).toBeVisible();
  // The body preserves raw text for copy and code, but bold prose and lists must read as they were written, not as source markers.
  await expect(thought.locator(".thought-body")).not.toContainText("**model**");
  await expect(thought.locator(".thought-body strong")).toHaveText("model");
});

test("work above a reply folds away as the reply lands, while the work after it stays open", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "workreply slow please");
  const turn = page.getByTestId("turn").last();
  const cards = turn.locator(".process-card");
  await expect(turn.getByTestId("interim-reply")).toContainText("The build is fine");
  // The stretch the agent is working in holds the command, and stays open...
  await expect(cards.last()).toContainText("npm test");
  await expect(cards.last().getByTestId("process-toggle")).toHaveAttribute("aria-expanded", "true");
  // ...while the one that ended in the reply has been read, so it folds shut on its own.
  await expect(cards.first().getByTestId("process-toggle")).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  // Settled, everything is shut, as an old chat opens.
  await expect(cards.first().getByTestId("process-toggle")).toHaveAttribute("aria-expanded", "false");
  await expect(cards.last().getByTestId("process-toggle")).toHaveAttribute("aria-expanded", "false");
});

test("a thought opened by hand stays open when its card is shut and opened again", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "showcase");
  const card = page.locator(".process-card").last();
  await openFold(page);
  const thought = card.getByTestId("thought-row").filter({ hasText: "Considering" });
  await thought.getByRole("button").first().click();
  await expect(thought.locator(".thought-body")).toBeVisible();
  // Shutting the card takes its rows out of the page; opening it draws them again. The row the user
  // opened is drawn open, not back at its first line.
  const toggle = card.getByTestId("process-toggle");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  // Shut long enough for the rows to leave the page, not just to be clipped.
  await expect(card.getByTestId("thought-row")).toHaveCount(0);
  await toggle.click();
  await expect(card.getByTestId("thought-row").filter({ hasText: "Considering" }).locator(".thought-body")).toBeVisible();
});
