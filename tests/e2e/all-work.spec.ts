// All work's rooms and its Bot filter: a room whose bot is waiting for an answer stands in Needs
// you, a bot's threads are one filter away across harnesses, and a card's chat switches the scope
// to its harness. A server of its own (port offset 14) because the test seeds bots, a room and a
// tagged thread that the shared suite's other specs must not see.
import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { showSidebar } from "./helpers.js";

const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 14;

const TAGGED = "thread from the fake-b bot";
const PLAIN = "untagged thread for all work";
const ROOM = "Waiting room";

let ctx: { server: ChildProcess; base: string; project: string } | null = null;

test.beforeAll(async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-all-work-"));
  const root = path.join(dir, "workspaces");
  mkdirSync(path.join(root, "proj"), { recursive: true });
  mkdirSync(path.join(root, "home"), { recursive: true });
  const configDir = path.join(dir, "awui");
  mkdirSync(configDir, { recursive: true });
  const env: NodeJS.ProcessEnv = { ...process.env, AWUI_CONFIG_DIR: configDir, AWUI_HARNESSES: "awui,fake,fake-b", AWUI_FAKE_AWUI: "1", HOME: path.join(root, "home"), WORKSPACE_ROOTS: root };
  for (const key of ["HOST", "PORT", "AUTH_USERNAME", "AUTH_PASSWORD", "AUTH_CREDENTIALS_FILE", "ALLOWED_HOSTS"]) delete env[key];
  env.PORT = String(PORT);
  env.XDG_STATE_HOME = path.join(dir, "state");
  env.THEME_FILE = path.join(dir, "none.yaml");
  const server = spawn(process.execPath, ["dist/server/server/index.js"], { env, stdio: ["ignore", "pipe", "pipe"] });
  let out = "";
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`server did not start:\n${out}`)), 20_000);
    const onData = (c: Buffer) => {
      out += c.toString();
      if (out.includes(`Local: http://127.0.0.1:${PORT}/`)) {
        clearTimeout(timer);
        resolve();
      }
    };
    server.stdout?.on("data", onData);
    server.stderr?.on("data", onData);
    server.once("exit", (code) => reject(new Error(`server exited (${code}):\n${out}`)));
  });
  ctx = { server, base: `http://127.0.0.1:${PORT}`, project: path.join(root, "proj") };
});

test.afterAll(async () => {
  if (!ctx || ctx.server.exitCode !== null) return;
  const exited = new Promise((r) => ctx?.server.once("exit", r));
  ctx.server.kill("SIGTERM");
  await exited;
});

/** A chat on `harnessId`, as `botId` when given, sent one prompt so the harness lists its session. */
async function startThread(page: Page, wsId: string, harnessId: string, text: string, botId?: string): Promise<void> {
  const { base } = ctx as NonNullable<typeof ctx>;
  const chat = (await (await page.request.post(`${base}/api/chats`, { data: { harnessId, workspaceId: wsId, ...(botId ? { botId } : {}) } })).json()) as { chatId: string };
  await page.request.post(`${base}/api/chats/${chat.chatId}/messages`, { data: { text } });
  // The server tags a bot's session once the harness names it, and titles the rest after the first
  // prompt; either one means the session is listed, which is what the board's card reads.
  await expect
    .poll(
      async () => {
        const list = (await (await page.request.get(`${base}/api/sessions`)).json()) as { sessions: Array<{ title: string; bot?: string }> };
        return list.sessions.some((s) => (botId ? s.bot === botId : s.title.includes(text)));
      },
      { timeout: 20_000 },
    )
    .toBe(true);
}

/** All work, opened from the palette by the words that still find it. */
async function openAllWork(page: Page): Promise<void> {
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("agent dashboard");
  await page.getByRole("option", { name: /^All work/ }).click();
  await expect(page.getByTestId("dashboard-board")).toBeVisible();
}

test("a waiting room needs you, the Bot filter shows that bot's thread, and its card switches the scope", async ({ page }) => {
  test.setTimeout(120_000);
  const { base, project } = ctx as NonNullable<typeof ctx>;
  const ws = (await (await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } })).json()) as { id: string };

  // Two bots on two harnesses: the room runs on the fake one, the tagged thread on fake-b.
  const roomBot = (await (await page.request.post(`${base}/api/bots`, { data: { name: "Room bot", harnessId: "fake" } })).json()) as { id: string };
  const fakeBBot = (await (await page.request.post(`${base}/api/bots`, { data: { name: "Fake B bot", harnessId: "fake-b", model: "fake/echo" } })).json()) as { id: string };
  await startThread(page, ws.id, "fake-b", TAGGED, fakeBBot.id);
  await startThread(page, ws.id, "fake", PLAIN);

  // A room whose one bot is asked a question it must ask back about: the run stays open, waiting on you.
  const room = (await (await page.request.post(`${base}/api/rooms`, { data: { name: ROOM, workspaceId: ws.id, members: [{ botId: roomBot.id }], leadBotId: roomBot.id } })).json()) as { room: { id: string } };
  await page.request.post(`${base}/api/rooms/${room.room.id}/messages`, { data: { text: "ask", mentions: [] } });
  await expect
    .poll(async () => ((await (await page.request.get(`${base}/api/rooms`)).json()) as Array<{ status: string; pendingCount: number }>).some((r) => r.status === "waiting" && r.pendingCount > 0), { timeout: 30_000 })
    .toBe(true);

  await page.goto(`${base}/`);
  await showSidebar(page);
  await openAllWork(page);

  // A waiting room is a card in Needs you, and says how many of its bots wait.
  const needs = page.getByRole("region", { name: "Needs you" });
  const roomCard = needs.getByTestId("dashboard-room").filter({ hasText: ROOM });
  await expect(roomCard).toBeVisible();
  await expect(roomCard).toContainText("1 waiting for you");
  // Its card opens the room itself.
  await roomCard.getByRole("button").first().click();
  await expect(page.getByTestId("room-view")).toBeVisible();
  await expect(page).toHaveURL(new RegExp(`room=${room.room.id}`));

  // The Bot filter: that bot's thread, on its own harness, with its model on the card; no
  // untagged thread, and no room (a room's summary names no members to match a bot against).
  await openAllWork(page);
  await page.getByRole("button", { name: "Bot", exact: true }).click();
  await page.getByRole("option", { name: /^Fake B bot/ }).click();
  const cards = page.getByTestId("dashboard-card");
  await expect(cards.filter({ hasText: TAGGED })).toHaveCount(1);
  await expect(cards.filter({ hasText: TAGGED })).toContainText("echo");
  await expect(cards.filter({ hasText: PLAIN })).toHaveCount(0);
  await expect(page.getByTestId("dashboard-room")).toHaveCount(0);

  // Opening the card closes the board and lands in that thread's own harness.
  await cards.filter({ hasText: TAGGED }).getByRole("button").first().click();
  await expect(page.getByTestId("dashboard-board")).toBeHidden();
  await expect(page.locator(".sidebar").getByRole("button", { name: "Harness: Fake B" })).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
});
