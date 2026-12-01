// The empty Team view's starter team: one form makes a chief of staff on Awui, a specialist on Fake, another on
// Fake B, and the room "Team" they share — and the toast's Undo takes exactly that back (the room archived, the
// bots deleted). A server of its own (port offset 13) because the test creates bots and a room that the shared
// suite's other specs must not see.
import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { chooseHarness, showSidebar } from "./helpers.js";

const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 13;

let ctx: { server: ChildProcess; base: string; project: string } | null = null;

test.beforeAll(async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-starter-team-"));
  const root = path.join(dir, "workspaces");
  mkdirSync(path.join(root, "proj"), { recursive: true });
  // The Awui scope's chats belong to the home workspace, and a workspace is only openable inside the root.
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

/** Awui's Team view, which the empty state draws. */
async function openTeam(page: Page): Promise<void> {
  await showSidebar(page);
  await chooseHarness(page, "Awui");
  await expect(page.getByRole("button", { name: /^Sidebar view: / })).toBeVisible();
  if ((await page.getByRole("button", { name: "Sidebar view: Team", exact: true }).count()) === 0) {
    await page.getByRole("button", { name: /^Sidebar view: / }).click();
    await page.getByRole("menuitemradio", { name: "Team", exact: true }).click();
  }
}

test("one form makes a chief, its specialists, and their room, and Undo leaves nothing of it", async ({ page }) => {
  const { base, project } = ctx as NonNullable<typeof ctx>;
  // The room runs in a registered project: opening it makes it this device's current one too.
  await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } });
  await page.goto(`${base}/`);
  await openTeam(page);

  const empty = page.getByTestId("team-empty");
  await expect(empty).toBeVisible();
  await empty.getByRole("button", { name: "Set up a starter team" }).click();
  const dialog = page.getByRole("dialog", { name: "Set up a starter team" });
  await expect(dialog).toBeVisible();

  // Before anything is created, the form says what each seat may do and suggests one harness per seat.
  await expect(dialog.getByText("Chief of staff")).toBeVisible();
  await expect(dialog.locator(".form-row").filter({ hasText: "Chief of staff" }).first()).toContainText("Read-only");
  const seats = dialog.getByTestId("starter-seat");
  await expect(seats).toHaveCount(2);
  // Each row carries every role chip, so a row is picked by its own role rather than by words its chips repeat.
  const implementer = dialog.locator('[data-testid="starter-seat"][data-role="implementer"]');
  await expect(implementer).toContainText("Can edit");
  await expect(implementer.getByRole("button", { name: "Harness for Implementer" })).toContainText("Fake");
  // Fake offers permission modes, Fake B does not: the field follows what the harness declares, never a fiction.
  await expect(implementer.getByRole("textbox", { name: "Permission mode for Implementer" })).toBeVisible();
  const reviewer = dialog.locator('[data-testid="starter-seat"][data-role="critic"]');
  await expect(reviewer).toContainText("Can edit · no permission modes");
  await expect(reviewer.getByRole("button", { name: "Harness for Reviewer" })).toContainText("Fake B");
  await expect(reviewer.getByRole("textbox", { name: "Permission mode for Reviewer" })).toHaveCount(0);
  // A writable harness in its read-only mode still reads as able to edit: the mode is a setting, not the limit.
  await implementer.getByRole("textbox", { name: "Permission mode for Implementer" }).fill("read-only");
  await expect(implementer).toContainText("Can edit · Read-only mode");
  await implementer.getByRole("textbox", { name: "Permission mode for Implementer" }).fill("");

  // Nothing exists before the button is pressed.
  expect(await (await page.request.get(`${base}/api/bots`)).json()).toEqual([]);
  await dialog.getByRole("button", { name: "Create starter team" }).click();
  await expect(dialog).toHaveCount(0);

  // The three bots, on the harnesses the form named, with the roles it named.
  await expect
    .poll(async () => {
      const bots = (await (await page.request.get(`${base}/api/bots`)).json()) as Array<{ name: string; harnessId: string; role: string }>;
      return bots.map((bot) => `${bot.name}:${bot.harnessId}:${bot.role}`).sort();
    })
    .toEqual(["Chief of staff:awui:lead", "Implementer:fake:implementer", "Reviewer:fake-b:critic"]);
  // One room named Team, the chief leading (a row names its lead by handle), all three as members.
  await expect
    .poll(async () => {
      const rooms = (await (await page.request.get(`${base}/api/rooms`)).json()) as Array<{ name: string; archived: boolean; leadName: string | null; memberCount: number }>;
      const room = rooms.find((r) => r.name === "Team");
      return room ? `${room.archived}|${room.leadName}|${room.memberCount}` : "none";
    })
    .toBe("false|chief-of-staff|3");
  await expect(page.locator('.sidebar [data-bot="Chief of staff"]')).toBeVisible();
  await expect(page.locator('.sidebar [data-bot="Implementer"]')).toBeVisible();
  await expect(page.locator('.sidebar [data-bot="Reviewer"]')).toBeVisible();
  await expect(page.getByRole("button", { name: "Open room Team" })).toBeVisible();

  // Undo takes exactly that back: the bots are deleted and the room is archived in place.
  const toast = page.getByTestId("toast");
  await expect(toast).toContainText("Starter team created");
  await toast.getByRole("button", { name: /^Undo/ }).click();
  await expect.poll(async () => ((await (await page.request.get(`${base}/api/bots`)).json()) as unknown[]).length).toBe(0);
  await expect
    .poll(async () => {
      const rooms = (await (await page.request.get(`${base}/api/rooms`)).json()) as Array<{ name: string; archived: boolean }>;
      return rooms.find((r) => r.name === "Team")?.archived ?? null;
    })
    .toBe(true);
  // Team is empty again, and the archived room is no live row.
  await expect(page.getByTestId("team-empty")).toBeVisible();
  await expect(page.getByRole("button", { name: "Open room Team" })).toHaveCount(0);
});
