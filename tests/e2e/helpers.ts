import { expect, type Locator, type Page } from "@playwright/test";

/** The actual glance, never the independent 40px shortcut rail under it. */
/** Open the actual Context column after a step that may have closed it. */
export async function openContext(page: Page): Promise<void> {
  const show = page.getByRole("button", { name: /^Show chat context(?:, .*)?$/ });
  if (await show.count()) await show.click();
  await expect(contextAside(page)).toBeVisible();
}
/** The actual glance. Closing it leaves no independent shortcut rail under it. */
export function contextAside(page: Page): Locator { return page.locator(".context-panel.is-expanded, .context-panel.is-floating"); }

/**
 * Show the sidebar's grouped Projects view in this browser, before the app boots: the sidebar's saved
 * view is Recent by default, and the folder heads, focus mode and drag order belong to Projects.
 */
export async function useProjectsView(page: Page): Promise<void> {
  await page.addInitScript(() => window.localStorage.setItem("awui.sidebarView", JSON.stringify("projects")));
}

/**
 * Keep the tab strip up from the first chat (Settings → This device → Open chats → Always tabs), before the app boots:
 * by default it waits for a second chat, and a test of the tabs themselves starts from one.
 */
export async function alwaysShowTabs(page: Page): Promise<void> {
  await page.addInitScript(() => window.localStorage.setItem("awui.openChats", JSON.stringify("always")));
}

/** A form's select (Select.tsx), by its field's name. What it holds is its `data-value`. */
export function selectField(scope: Page | Locator, label: string): Locator { return scope.getByRole("button", { name: label, exact: true }); }

/** Choose an option of a form's select, as a person does: open it, press the row. */
export async function pickOption(scope: Page | Locator, label: string, option: string): Promise<void> {
  await selectField(scope, label).click();
  await scope.getByRole("listbox", { name: label, exact: true }).getByRole("option", { name: option, exact: true }).click();
}

/** Leave a focused project for the all-projects list: the head is one switch button whose menu starts with "All projects". */
export async function showAllProjects(page: Page): Promise<void> {
  await page.locator(".focus-switch").click();
  await page.getByRole("menuitem", { name: "All projects" }).click();
}

/**
 * Make the sidebar usable. On phones it is a drawer; `isVisible()` is not a
 * reliable signal mid-transition, so decide by layout and the drawer's state.
 */
export async function showSidebar(page: Page): Promise<void> {
  // Wait for the app shell; before bootstrap finishes neither layout exists yet.
  await expect(page.locator(".chat-header")).toBeVisible();
  const menu = page.getByRole("button", { name: "Open menu" });
  if (!(await menu.isVisible())) return;
  const sidebar = page.locator(".sidebar");
  if (!(await sidebar.evaluate((el) => el.classList.contains("is-open")))) await menu.click();
  await expect(sidebar).toBeInViewport({ ratio: 0.95 });
}

/**
 * The New chat control this layout shows: the head's plus on a pointer, and on a phone the drawer's
 * own sticky pill (its head keeps only the harness title and the close button).
 */
async function clickNewChat(page: Page): Promise<void> {
  const head = page.getByRole("button", { name: "New chat", exact: true });
  if (await head.isVisible()) await head.click();
  else await page.getByRole("button", { name: "New chat in folder" }).click();
}

/** Open the app (this machine needs no sign-in) and pick a project through the folder browser. */
export async function signInAndOpen(page: Page, project = "alpha"): Promise<void> {
  await page.goto("/");
  await showSidebar(page);
  // "New chat" shows the start screen with the folder picker open over it (a
  // restored tab shows its chat instead, and New chat leaves that tab open).
  await clickNewChat(page);
  const dialog = page.getByRole("dialog", { name: "Choose a project folder" });
  // The picker opens wherever the server last had a folder open (shared across
  // tests), so name the folder outright instead of trusting its start point.
  const path = dialog.getByLabel("Or type a path");
  await path.fill(`${process.env.AWUI_E2E_ROOT as string}/${project}`);
  // Enter submits the form at once; a click on Open would first wait out the dialog's entrance (~0.5 s, every test).
  await path.press("Enter");
  await expect(dialog).toBeHidden();
  // The folder picked, not the one the dialog started in: a chat sent now belongs to it.
  await expect(page.getByRole("heading", { name: new RegExp(`^What should .* (do in|work on) ${project}\\?$`) })).toBeVisible();
}

/** Play every CSS and Web animation at a tenth of its speed, so a busy machine (200 ms a frame) still paints several between its ends. */
export async function slowMotion(page: Page, playbackRate = 0.1): Promise<void> {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Animation.enable");
  await cdp.send("Animation.setPlaybackRate", { playbackRate });
}

/**
 * Start every animation the app names `id` paused, until `releaseMotion`: a slow machine can take longer between two
 * calls of a test than the whole move lasts, so one looked for after the click that starts it may already be over.
 */
export async function holdMotion(page: Page, id: string): Promise<void> {
  await page.evaluate((id) => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (frames, options) {
      const run = animate.call(this, frames, options);
      if (run.id === id) run.pause();
      return run;
    };
    (window as unknown as { releaseMotion?: () => void }).releaseMotion = () => { Element.prototype.animate = animate; };
  }, id);
}

/** Let the moves `holdMotion` stopped, and any new one, play. */
export async function releaseMotion(page: Page, id: string): Promise<void> {
  await page.evaluate((id) => {
    (window as unknown as { releaseMotion?: () => void }).releaseMotion?.();
    for (const run of document.getAnimations()) if (run.id === id) run.play();
  }, id);
}

/** Pick the sidebar's harness from its menu. */
export async function chooseHarness(page: Page, harness: string): Promise<void> {
  await page.getByRole("complementary", { name: "Sessions" }).getByRole("button", { name: /^Harness: / }).click();
  await page.getByRole("listbox", { name: "Harness" }).getByRole("option", { name: harness, exact: true }).click();
}


/** Open the Settings dialog (gear left of the collapse button). */
export async function openSettings(page: Page): Promise<void> {
  await showSidebar(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Settings" })).toBeVisible();
}

export async function newChat(page: Page, harness?: string): Promise<void> {
  await showSidebar(page);
  if (harness) await chooseHarness(page, harness);
  await clickNewChat(page);
  // The folder picker opens over the start screen; Escape keeps the current folder.
  const picker = page.getByRole("dialog", { name: "Choose a project folder" });
  await expect(picker).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(picker).toBeHidden();
  // A fresh chat always opens as the hero; wait for it rather than for "Idle",
  // which the previous chat may already show.
  await expect(page.getByRole("heading", { name: /^What should .*(do in|work on)/ })).toBeVisible();
  // A chat exists here (a restored tab, or the box already sent once), so the
  // status and the stream are live; the start screen has neither.
  const status = page.getByTestId("chat-status");
  if (await status.isVisible()) {
    await expect(status).toHaveText("Idle");
    await expect(page.getByTestId("connection")).toHaveText("Connected");
  }
}

export async function send(page: Page, text: string): Promise<void> {
  // A closing dialog keeps the page inert until it is gone (Dialog.tsx, 120 ms), and fill() into an inert box types nothing.
  await expect(page.locator("dialog[open]")).toHaveCount(0);
  await page.getByRole("textbox", { name: "Message" }).fill(text);
  await page.getByRole("button", { name: "Send", exact: true }).click();
}

/** Send and wait until that turn's answer has finished (not just the "Idle" label). */
export async function sendAndWait(page: Page, text: string): Promise<void> {
  const turns = page.getByTestId("turn");
  const before = await turns.count();
  await send(page, text);
  await expect(turns).toHaveCount(before + 1, { timeout: 15_000 });
  await expect(turns.last().getByTestId("answer")).toBeVisible({ timeout: 20_000 });
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  // Tests open Context explicitly from the control they are about to inspect.
}

/**
 * A chat, so its composer exists: New chat shows the start screen (agent and
 * folder chips only), and the model, thinking, permission, stash, and menu
 * controls belong to a chat. One prompt makes one.
 */
export async function openChat(page: Page, harness?: string): Promise<void> {
  await newChat(page, harness);
  await sendAndWait(page, "hello");
}
/** Create an existing OpenCode fixture chat; the caller decides whether to send a prompt. */
export async function openCodeChat(page: Page) {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = await (await page.request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json() as { id: string };
  const chat = await (await page.request.post("/api/chats", { data: { harnessId: "opencode", workspaceId: ws.id } })).json() as { chatId: string };
  await page.goto(`/#chat=${chat.chatId}`);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  return chat.chatId;
}


/** A chat with no model call in it yet: a harness command answers, so its usage panel has no token sections. */
export async function commandChat(page: Page): Promise<void> {
  await newChat(page);
  await send(page, "/fake-status");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
}

/**
 * The chat composer's draft, to assert on (`.toBe`, `.toMatch`). Its box is
 * contenteditable (ChipEditor, for the chips in the sentence), which
 * `toHaveValue` does not read, so this polls the `value` the element carries.
 */
export function expectDraft(box: Locator) {
  return expect.poll(() => box.evaluate((el) => (el as unknown as { value: string }).value));
}

/**
 * Open the status island above the composer, at one of its sections. It says one thing at a time, so what a chat has
 * waiting (its queue, plan, jobs, recap) is read here. Opens it again if a press elsewhere has shut it.
 */
export async function openIsland(page: Page, section?: "Activity" | "Queue" | "Plan" | "Recap" | "Git" | "Context"): Promise<Locator> {
  const stack = page.locator(".status-stack.is-island").first();
  await expect(stack).toBeVisible({ timeout: 15_000 });
  await expect(async () => {
    if (!(await stack.evaluate((el) => el.classList.contains("is-open")))) {
      const pill = stack.locator(".island-pill");
      // A pill that leads elsewhere (a waiting request) leaves the sections to the bubble.
      const opens = (await pill.count()) > 0 && (await pill.getAttribute("aria-expanded")) !== null;
      await (opens ? pill : stack.getByTestId("island-bubble")).click({ timeout: 1_000 });
      await expect(stack).toHaveClass(/is-open/, { timeout: 500 });
    }
    if (!section) return;
    const strip = stack.getByRole("group", { name: "Status sections" });
    if (await strip.count()) await strip.getByRole("button", { name: section }).click({ timeout: 1_000 });
    // A lone section has no strip, and it may not be the one asked for yet (a recap comes as its turn ends).
    await expect(stack.locator(`.stack-body.is-${section.toLowerCase()}:not(.is-leaving)`)).toBeVisible({ timeout: 500 });
  }).toPass({ timeout: 15_000 });
  return stack;
}

/** The open section's rows on the island's one grid (DESIGN.md): every fold's chevron and every row's arrow in the last column, every title at one x. */
export async function expectIslandColumns(island: Locator): Promise<void> {
  await expect.poll(() => island.evaluate((stack) => {
    const surface = stack.querySelector(".island")!.getBoundingClientRect();
    const read = (selector: string, at: (box: DOMRect) => number) =>
      [...new Set([...stack.querySelectorAll(`.stack-body:not(.is-leaving) ${selector}`)].map((el) => el.getBoundingClientRect()).filter((box) => box.width > 0).map((box) => Math.round(at(box))))];
    return {
      marks: read(":is(.fold-chevron, .context-row-button:last-child > svg)", (box) => surface.right - (box.left + box.right) / 2),
      titles: read(":is(.context-row-title, .git-file-path, .todo-phase-numeral)", (box) => box.left - surface.left),
    };
  })).toEqual({ marks: [27], titles: [47] });
}
