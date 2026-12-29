// Transcript order under overlapping streams, surface by surface: the Awui stand-in, a coding
// chat on `fake`, the chat a handoff opens, a delegated child, a queued Then step, a side chat,
// a room's turn of two bots, the Awui scope's Team rows, and the All work board. Each asserts what
// the document draws (prompt, tool rows, answer) while the chat runs and again after a reload,
// which is the history path. Opening a chat from Team or All work shows the same transcript order
// the chat itself drew. The server is this spec's own (port offset 9), so nothing here depends on,
// or disturbs, another spec's chats. The side-chat case uses GRO-43's landed "Ask about this turn"
// control, untouched here.
import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { alwaysShowTabs, chooseHarness, openIsland, send, showSidebar } from "./helpers.js";

// The strip from the first chat on: these tests read or press its tabs.
test.beforeEach(({ page }) => alwaysShowTabs(page));

const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 9;

const MAIN = '[data-pane="main"]';
const SIDE = '[data-pane="side"]';

/** The prompts each surface sends, so the expected order below names the words a reader sees. */
const STAND_IN = "tool slow standby check";
const CODING = "tool slow coding check";
const DELEGATED = "delegate a short task to another agent";
const CHAINED = "slow and long work for the chain";
const QUEUED = "the queued step";
const QUESTION = "Why this approach?";

/** The chat that delegates, is chained and then queues a step: the order its three turns keep. */
const CHAIN_ORDER = [`prompt:${DELEGATED}`, "tool:delegate_task", "tool:thread_wait", "answer", `prompt:${CHAINED}`, "answer", `prompt:${QUEUED}`, "answer"];

let root = "";
let base = "";
let server: ChildProcess | null = null;

test.beforeAll(async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-ordering-"));
  root = path.join(dir, "workspaces");
  // The Awui scope's chats belong to the home workspace (it takes no project folder), and a
  // workspace is only openable inside a root: home lives under the root, not in the developer's.
  for (const name of ["home", "alpha"]) mkdirSync(path.join(root, name), { recursive: true });
  const configDir = path.join(dir, "awui");
  mkdirSync(configDir, { recursive: true });
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    AWUI_CONFIG_DIR: configDir,
    AWUI_HARNESSES: "awui,fake,fake-b",
    AWUI_FAKE_AWUI: "1",
    // Match the main fixture's pacing so the running-send submenu remains usable before settle.
    AWUI_FAKE_DELAY_MS: process.env.AWUI_FAKE_DELAY_MS ?? "60",
    HOME: path.join(root, "home"),
    WORKSPACE_ROOTS: root,
  };
  for (const key of ["HOST", "PORT", "AUTH_USERNAME", "AUTH_PASSWORD", "AUTH_CREDENTIALS_FILE", "ALLOWED_HOSTS"]) delete env[key];
  env.PORT = String(PORT);
  env.XDG_STATE_HOME = path.join(dir, "state");
  env.THEME_FILE = path.join(dir, "none.yaml");
  const child = spawn(process.execPath, ["dist/server/server/index.js"], { env, stdio: ["ignore", "pipe", "pipe"] });
  let out = "";
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`server did not start:\n${out}`)), 20_000);
    const onData = (chunk: Buffer) => {
      out += chunk.toString();
      if (out.includes(`Local: http://127.0.0.1:${PORT}/`)) {
        clearTimeout(timer);
        resolve();
      }
    };
    child.stdout?.on("data", onData);
    child.stderr?.on("data", onData);
    child.once("exit", (code) => reject(new Error(`server exited (${code}):\n${out}`)));
  });
  server = child;
  base = `http://127.0.0.1:${PORT}`;
});

test.afterAll(async () => {
  if (!server || server.exitCode !== null) return;
  const exited = new Promise((resolve) => server?.once("exit", resolve));
  server.kill("SIGTERM");
  await exited;
  // This spec owns its whole sandbox, not one project's folder.
  rmSync(path.dirname(root), { recursive: true, force: true });
});

const tab = (page: Page, title: RegExp) => page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab", { name: title });
const main = (page: Page) => page.locator(MAIN);
const promptsIn = (scope: ReturnType<Page["locator"]>) => scope.getByTestId("user-prompt");
const answersIn = (scope: ReturnType<Page["locator"]>) => scope.getByTestId("answer");

/**
 * The transcript's markers in the order the document draws them: a prompt's own words, a call's
 * name, or the answer. A shut fold holds no rows at all (Collapse unmounts them), so the cards
 * that have a toggle are opened first — what a reader sees, in the place it stands.
 */
async function transcriptOrder(page: Page, pane: typeof MAIN | typeof SIDE = MAIN): Promise<string[]> {
  const scope = page.locator(pane);
  for (let guard = 0; guard < 30; guard += 1) {
    const shut = scope.locator('.process-card [data-testid="process-toggle"][aria-expanded="false"]').first();
    if ((await shut.count()) === 0) break;
    await shut.click();
  }
  return scope.evaluate((el) =>
    [...el.querySelectorAll<HTMLElement>('[data-testid="user-prompt"], [data-testid="tool-row"], [data-testid="answer"]')].map((row) => {
      if (row.dataset.testid === "user-prompt") return `prompt:${(row.textContent ?? "").trim()}`;
      if (row.dataset.testid === "tool-row") return `tool:${row.dataset.tool ?? ""}`;
      return "answer";
    }),
  );
}

/** The room's own markers: the user's message once, then each bot's run in the room's rank order. */
async function roomOrder(page: Page): Promise<string[]> {
  return page.getByTestId("room-view").evaluate((el) =>
    [...el.querySelectorAll<HTMLElement>('[data-testid="room-user-message"], [data-testid="bot-run"]')].map((row) =>
      row.dataset.testid === "room-user-message" ? "user" : `run:${row.dataset.member ?? ""}`,
    ),
  );
}

/** A start screen on this server: the harness chosen, the folder by path, then the hero it opens on. */
async function startChat(page: Page, harness: "Awui" | "Fake", project = "alpha"): Promise<void> {
  await showSidebar(page);
  await chooseHarness(page, harness);
  await page.getByRole("button", { name: "New chat", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "Choose a project folder" });
  const hero = page.getByRole("heading", { name: harness === "Awui" ? /^Ask anything$/ : new RegExp(`^What should ${harness} do in ${project}\\?$`) });
  // Either one may take a moment to arrive; asking about the picker at once would miss it.
  await expect(picker.or(hero).first()).toBeVisible();
  if (await picker.isVisible()) {
    // The picker opens wherever the server last had a folder; name this project outright.
    await picker.getByLabel("Or type a path").fill(path.join(root, project));
    await picker.getByRole("button", { name: "Open", exact: true }).click();
    await expect(picker).toBeHidden();
  }
  await expect(hero).toBeVisible();
}

/** A bot on the `fake` harness, made through the room editor's only entry, leaving the room dialog open. */
async function makeBot(page: Page, name: string): Promise<void> {
  await page.getByRole("button", { name: /^(New bot|Create a bot)$/ }).click();
  // A new bot starts on the server's first harness (the Awui stand-in here); the room's bots run on `fake`.
  // The bot form is a dialog of its own; the composers behind it have model chips too.
  const editor = page.getByRole("dialog", { name: "New bot" });
  await editor.getByTestId("model-picker").click();
  await editor.getByRole("group", { name: "Harness" }).getByRole("button", { name: "Fake", exact: true }).click();
  await page.keyboard.press("Escape");
  await page.getByLabel("Bot name").fill(name);
  await page.getByRole("button", { name: "Create bot" }).click();
  await expect(page.getByRole("button", { name: `Add ${name}` })).toBeVisible({ timeout: 10_000 });
}

test("each surface keeps its transcript in order, live and after a reload", async ({ page }) => {
  // Nine surfaces in one page: the server's own runs and reloads, not a slow matrix.
  test.setTimeout(300_000);
  // The side pane (a delegated child, a side chat) needs the split layout a phone does not have.
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto(`${base}/`);
  await showSidebar(page);

  await test.step("the Awui stand-in and a coding chat stream at once", async () => {
    await startChat(page, "Awui");
    await send(page, STAND_IN);
    // The stand-in's run is still streaming: the coding chat starts while it goes.
    await startChat(page, "Fake");
    await send(page, CODING);
    await expect(answersIn(main(page)).last()).toBeVisible({ timeout: 30_000 });
    await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 30_000 });
    // A prompt has one bubble and one answer, in that order, with the tool row between them. A run
    // settles before its order is read: a reply still streaming sits in a different place (the fold).
    await expect(promptsIn(main(page))).toHaveText([CODING]);
    await expect(answersIn(main(page))).toHaveText([/^Echo: tool slow coding check/]);
    await expect.poll(() => transcriptOrder(page)).toEqual([`prompt:${CODING}`, "tool:read", "answer"]);

    await tab(page, /standby check/).click();
    await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 30_000 });
    await expect(answersIn(main(page))).toHaveText([/^Echo: tool slow standby check/], { timeout: 30_000 });
    await expect.poll(() => transcriptOrder(page)).toEqual([`prompt:${STAND_IN}`, "tool:read", "answer"]);

    // The history path: the same chats, replayed from the server, in the same order.
    await page.reload();
    await expect(tab(page, /standby check/)).toHaveAttribute("aria-selected", "true");
    await expect.poll(() => transcriptOrder(page)).toEqual([`prompt:${STAND_IN}`, "tool:read", "answer"]);
    await tab(page, /coding check/).click();
    await expect.poll(() => transcriptOrder(page)).toEqual([`prompt:${CODING}`, "tool:read", "answer"]);
  });

  await test.step("a handoff names the new chat above the turns it copied", async () => {
    await page.getByRole("button", { name: "Hand off from Fake to another harness", exact: true }).click();
    await page.getByRole("listbox", { name: "Hand off to" }).getByRole("option", { name: "Fake B", exact: true }).click();
    await expect(page.getByRole("dialog", { name: "Hand off to Fake B" })).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
    // The banner comes first, above the conversation it describes.
    const banner = page.getByText(/^Continued from Fake · copied 1 turn/);
    await expect(banner).toBeVisible();
    await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 30_000 });
    await expect.poll(() => transcriptOrder(page)).toEqual([`prompt:${CODING}`, "tool:read", "answer"]);

    // The banner is the app's own line, not a stored item: it is gone after a reload, and the copied turns keep their order.
    await page.reload();
    await expect(page.getByText(/^Continued in Fake B/)).toHaveCount(0);
    await expect.poll(() => transcriptOrder(page)).toEqual([`prompt:${CODING}`, "tool:read", "answer"]);
  });

  await test.step("a delegated child keeps its own order beside its parent", async () => {
    await startChat(page, "Fake");
    await send(page, DELEGATED);
    await openIsland(page, "Activity");
    const rows = page.getByRole("list", { name: "Delegated tasks" }).getByTestId("task-row");
    await expect(rows).toHaveCount(1, { timeout: 30_000 });
    await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 30_000 });
    await openIsland(page, "Activity");
    await rows.first().getByRole("button", { name: "Open" }).click();
    const beside = page.getByRole("region", { name: "Chat beside" });
    await expect(beside).toBeVisible();
    // The child was given the brief as its prompt and answered it. Its brief runs no tool, so this
    // transcript's order is two markers: the prompt, then the answer.
    await expect(answersIn(beside).last()).toHaveText([/^Echo: Reply with the word child\./], { timeout: 30_000 });
    await expect.poll(() => transcriptOrder(page, SIDE)).toEqual(["prompt:Reply with the word child.", "answer"]);
    // Shut again: two composers named "Message" would make every later send ambiguous.
    await beside.getByRole("button", { name: "Close the chat beside" }).click();
    await expect(beside).toHaveCount(0);
  });

  await test.step("a queued Then step runs after the run it waited on", async () => {
    await send(page, CHAINED);
    await expect(page.getByTestId("chat-status")).toHaveText("Working", { timeout: 15_000 });
    await page.getByRole("textbox", { name: "Message" }).fill(QUEUED);
    await page.getByRole("button", { name: "More send actions" }).click();
    await page.getByRole("menuitem", { name: "Then…", exact: true }).click();
    await page.getByRole("menu", { name: "Then hand off to" }).getByRole("menuitem", { name: /^Then, after the run/ }).click({ timeout: 8_000 });
    // This draft is the sole queued step; its Then chip marks the time at which it runs.
    await openIsland(page, "Queue");
    await expect(page.getByTestId("chain-row")).toHaveText([/Then, after the run\s*the queued step/]);
    await expect(promptsIn(main(page))).toHaveText([DELEGATED, CHAINED, QUEUED], { timeout: 60_000 });
    await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 30_000 });
    await expect.poll(() => transcriptOrder(page)).toEqual(CHAIN_ORDER);
    // The history path: the delegated turn, the chained one and the queued one replay in that order.
    await page.reload();
    await expect.poll(() => transcriptOrder(page)).toEqual(CHAIN_ORDER);
  });

  await test.step("a side chat answers in its own transcript, in order", async () => {
    await tab(page, /standby check/).click();
    const turn = main(page).getByTestId("turn").first();
    await turn.getByRole("button", { name: "More actions for this reply" }).click();
    await turn.getByRole("menuitem", { name: "Ask about this turn" }).click();
    const dialog = page.getByRole("dialog", { name: /^Ask about turn \d+$/ });
    await expect(dialog).toBeVisible();
    await dialog.getByLabel("Question about this turn").fill(QUESTION);
    await dialog.getByRole("button", { name: "Ask", exact: true }).click();
    const beside = page.getByRole("region", { name: "Chat beside" });
    await expect(beside).toBeVisible();
    await expect(answersIn(beside).last()).toBeVisible({ timeout: 30_000 });
    await expect(beside.getByTestId("side-status")).toHaveText("Idle", { timeout: 30_000 });
    const order = await transcriptOrder(page, SIDE);
    // The question comes first and carries the words that were asked. The parent turn goes with it
    // as a record, and that record's own words run the stand-in's script again: a call, then the reply.
    expect(order).toHaveLength(3);
    expect(order[0]).toContain(QUESTION);
    expect(order.slice(1)).toEqual(["tool:read", "answer"]);
  });

  await test.step("a room's turn holds its message once, then each bot's run in rank order", async () => {
    // Rooms are the Awui scope's list: the sidebar's harness picks whose list is showing, and the
    // open chat stays where it was.
    await tab(page, /coding check/).click();
    await chooseHarness(page, "Awui");
    await page.getByRole("button", { name: "Filters", exact: true }).click();
    await page.locator(".filter-menu").getByRole("button", { name: "New room" }).click();
    await makeBot(page, "Order First");
    await makeBot(page, "Order Second");
    await page.getByLabel("Room name").fill("Order Room");
    // A room's folder is its own choice; its default is whichever folder the page last held.
    await page.getByRole("button", { name: "Room workspace" }).click();
    await page.getByRole("listbox", { name: "Room workspace" }).getByRole("option", { name: "alpha", exact: true }).click();
    await page.getByRole("button", { name: "Add Order First" }).click();
    await page.getByRole("button", { name: "Add Order Second" }).click();
    await page.getByRole("button", { name: "Create room" }).click();
    await page.getByRole("button", { name: "Open room Order Room" }).click();
    await expect(page.getByTestId("room-view")).toBeVisible({ timeout: 10_000 });
    // Both bots addressed by handle: the run order is the room's rank order, not the mention order.
    const message = page.getByLabel("Message the room");
    await message.fill("roomtwice @");
    await page.getByRole("option", { name: /order first/i }).click();
    await message.pressSequentially("@");
    await page.getByRole("option", { name: /order second/i }).click();
    await page.getByRole("button", { name: "Send to the room" }).click();
    await expect.poll(() => page.getByTestId("room-status").textContent(), { timeout: 60_000 }).toBe("Idle");
    await expect(page.getByTestId("bot-run")).toHaveCount(2);
    await expect(page.getByTestId("room-user-message")).toContainText("roomtwice");
    expect(await roomOrder(page)).toEqual(["user", "run:Order First", "run:Order Second"]);

    // The room's own history path: its records replay once, in the same order.
    await page.reload();
    await expect(tab(page, /Order Room/)).toHaveAttribute("aria-selected", "true");
    await expect(page.getByTestId("room-view")).toBeVisible({ timeout: 20_000 });
    await expect(page.getByTestId("bot-run")).toHaveCount(2);
    await expect(page.getByTestId("room-user-message")).toHaveCount(1);
    expect(await roomOrder(page)).toEqual(["user", "run:Order First", "run:Order Second"]);
  });

  await test.step("Team rows keep the bots and the room in order, live and after a reload", async () => {
    // Team is the Awui scope's own view: the room's bots stand there with the room below them.
    await chooseHarness(page, "Awui");
    await page.getByRole("button", { name: /^Sidebar view: / }).click();
    await page.getByRole("menuitemradio", { name: "Team", exact: true }).click();
    await expect(page.getByRole("button", { name: "Sidebar view: Team" })).toBeVisible();
    // Both bots were made in rank order and neither holds a thread yet: their cards stand in that
    // order above the rooms, which name the room this turn ran in.
    const cards = page.getByTestId("team-bot");
    await expect(cards).toHaveCount(2);
    await expect(cards.nth(0)).toContainText("Order First");
    await expect(cards.nth(1)).toContainText("Order Second");
    const teamRoom = page.getByTestId("rooms-group").getByRole("button", { name: "Open room Order Room" });
    await expect(teamRoom).toBeVisible();
    // Opening the room from Team's rows shows the same turn: one message, then each bot's run in rank order.
    await teamRoom.click();
    await expect(page.getByTestId("room-view")).toBeVisible({ timeout: 20_000 });
    await expect(page.getByTestId("bot-run")).toHaveCount(2);
    expect(await roomOrder(page)).toEqual(["user", "run:Order First", "run:Order Second"]);

    // The history path: Team is the saved view, so the cards are there after a reload and the room replays in the same order.
    await page.reload();
    await showSidebar(page);
    await chooseHarness(page, "Awui");
    await expect(page.getByTestId("team-bot").nth(0)).toContainText("Order First");
    await expect(page.getByTestId("team-bot").nth(1)).toContainText("Order Second");
    await expect(tab(page, /Order Room/)).toHaveAttribute("aria-selected", "true");
    await expect(page.getByTestId("room-view")).toBeVisible({ timeout: 20_000 });
    await expect(page.getByTestId("bot-run")).toHaveCount(2);
    expect(await roomOrder(page)).toEqual(["user", "run:Order First", "run:Order Second"]);
  });

  await test.step("All work lists the same chats and rooms, and each opens in order", async () => {
    /** All work, opened from the palette by the words that still find it. */
    const openAllWork = async () => {
      await showSidebar(page);
      await page.keyboard.press("Control+k");
      await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("agent dashboard");
      await page.getByRole("option", { name: /^All work/ }).click();
      await expect(page.getByTestId("dashboard-board")).toBeVisible();
    };
    await openAllWork();
    // The interleaved chats and the room all reached the board: the chained chat as a session card
    // and the room as a room card, both settled and so done for now.
    const board = page.getByTestId("dashboard-board");
    await expect(board.getByTestId("dashboard-card").filter({ hasText: "delegate a short" })).toHaveCount(1);
    await expect(board.getByTestId("dashboard-room").filter({ hasText: "Order Room" })).toHaveCount(1);
    // The session card opens the chat itself, whose transcript keeps the delegated, chained and queued turns in order.
    await board.getByTestId("dashboard-card").filter({ hasText: "delegate a short" }).getByRole("button").first().click();
    await expect(page.getByTestId("dashboard-board")).toBeHidden();
    await expect.poll(() => transcriptOrder(page)).toEqual(CHAIN_ORDER);
    // The room card opens the room itself: the message once, then each bot's run in rank order.
    await openAllWork();
    await page.getByTestId("dashboard-board").getByTestId("dashboard-room").filter({ hasText: "Order Room" }).getByRole("button").first().click();
    await expect(page.getByTestId("room-view")).toBeVisible({ timeout: 20_000 });
    await expect(page.getByTestId("bot-run")).toHaveCount(2);
    expect(await roomOrder(page)).toEqual(["user", "run:Order First", "run:Order Second"]);

    // The history path: after a reload the board still lists the same session card and room card.
    await page.reload();
    await openAllWork();
    await expect(page.getByTestId("dashboard-board").getByTestId("dashboard-card").filter({ hasText: "delegate a short" })).toHaveCount(1);
    await expect(page.getByTestId("dashboard-board").getByTestId("dashboard-room").filter({ hasText: "Order Room" })).toHaveCount(1);
  });
});
