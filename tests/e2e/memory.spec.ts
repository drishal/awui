// The shared Memory book in the actual UI. Its own server and book folder are required: no shared config,
// no real ~/.pi, no another spec's state. Offset 18 is unused by the other private servers under one shard.
import { type ChildProcess, spawn, execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, test, type Locator, type Page } from "@playwright/test";

const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 18;
let ctx: { server: ChildProcess; base: string; project: string; book: string; configFile: string; root: string } | null = null;

function dialog(page: Page): Locator {
  return page.getByRole("dialog", { name: "Memory", exact: true });
}

test.beforeAll(async () => {
  // Not in /tmp: a folder there has no project of its own in the book.
  mkdirSync("test-results", { recursive: true });
  const root = mkdtempSync(path.resolve("test-results", "memory-e2e-"));
  const project = path.join(root, "workspaces", "proj");
  const configDir = path.join(root, "config");
  const book = path.join(root, "book");
  mkdirSync(project, { recursive: true });
  mkdirSync(configDir, { recursive: true });
  execFileSync("git", ["init", "-q"], { cwd: project });
  execFileSync("git", ["remote", "add", "origin", "git@github.com:person/Memory-Project.git"], { cwd: project });
  mkdirSync(path.join(book, "user", "appendix"), { recursive: true });
  mkdirSync(path.join(book, "projects", "github-com-person-memory-project"), { recursive: true });
  const configFile = path.join(configDir, "config.yml");
  writeFileSync(configFile, `memory:\n  enabled: true\n  dir: ${JSON.stringify(book)}\n`);
  writeFileSync(path.join(book, "user", "preferences.md"), "---\nsummary: How you work\n---\n# Preferences\n\n## Workflow\n- 2026-12-25 · concise answers\n- 2026-12-25 · remember the cobalt harness\n");
  writeFileSync(path.join(book, "user", "appendix", "debug-session.md"), "---\nsummary: Debug session · 2026-12-25\n---\n# Debug session\n\nA long write-up with **bold** evidence.\n");
  writeFileSync(path.join(book, "projects", "github-com-person-memory-project", "decisions.md"), "---\nsummary: Decisions\n---\n# Decisions\n\n## Product\n- 2026-12-25 · a project-only decision\n");
  const env: NodeJS.ProcessEnv = { ...process.env, AWUI_CONFIG_DIR: configDir, AWUI_HARNESSES: "fake,fake-b", WORKSPACE_ROOTS: path.dirname(project), PORT: String(PORT), XDG_STATE_HOME: path.join(root, "state"), THEME_FILE: path.join(root, "none.yaml"), AWUI_HERDR: "0", PI_MEMORY_DIR: "" };
  for (const key of ["HOST", "AUTH_USERNAME", "AUTH_PASSWORD", "AUTH_CREDENTIALS_FILE", "ALLOWED_HOSTS"]) delete env[key];
  const server = spawn(process.execPath, ["dist/server/server/index.js"], { env, stdio: ["ignore", "pipe", "pipe"] });
  let out = "";
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`memory server did not start:\n${out}`)), 20_000);
    const onData = (chunk: Buffer) => { out += chunk.toString(); if (out.includes(`Local: http://127.0.0.1:${PORT}/`)) { clearTimeout(timer); resolve(); } };
    server.stdout?.on("data", onData);
    server.stderr?.on("data", onData);
    server.once("exit", (code) => { clearTimeout(timer); reject(new Error(`memory server exited (${code}):\n${out}`)); });
  });
  ctx = { server, base: `http://127.0.0.1:${PORT}`, project, book, configFile, root };
});

test.afterAll(async () => {
  if (ctx?.server && ctx.server.exitCode === null) {
    const exited = new Promise((resolve) => ctx?.server.once("exit", resolve));
    ctx.server.kill("SIGTERM");
    await exited;
  }
  if (ctx) rmSync(ctx.root, { recursive: true, force: true });
});

test.beforeEach(async () => {
  if (ctx) await (await fetch(`${ctx.base}/api/settings`, { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ memoryEnabled: true, memoryDir: ctx.book }) })).json();
});

async function openMemory(page: Page, project = false): Promise<Locator> {
  const { base, project: cwd } = ctx as NonNullable<typeof ctx>;
  let at = "";
  if (project) {
    const workspace = (await (await page.request.post(`${base}/api/workspaces/open`, { data: { path: cwd } })).json()) as { id: string };
    const chat = (await (await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId: workspace.id } })).json()) as { chatId: string };
    at = `#chat=${chat.chatId}`;
  }
  await page.goto(`${base}/${at}`);
  await page.getByRole("button", { name: "Commands", exact: true }).click();
  await page.getByRole("option", { name: "Memory", exact: true }).click();
  const memory = dialog(page);
  await expect(memory).toBeVisible();
  await expect(memory.getByRole("button", { name: /^Preferences .*How you work$/ })).toBeVisible();
  return memory;
}

test("the palette opens a book, searches, adds and edits with Undo, and scopes a project", async ({ page }) => {
  const memory = await openMemory(page, true);
  await expect(memory.getByRole("button", { name: "Appendix · Debug session", exact: false })).toBeVisible();
  await memory.getByRole("searchbox", { name: "Search memory", exact: true }).fill("cobalt");
  await expect(memory.getByRole("button", { name: /Workflow.*remember the cobalt harness/s }).first()).toBeVisible();
  await memory.getByRole("button", { name: /Workflow.*remember the cobalt harness/s }).first().click();
  await expect(memory.getByRole("list", { name: "Workflow notes" })).toContainText("cobalt harness");
  await memory.getByRole("searchbox", { name: "Search memory", exact: true }).fill("");
  await expect(memory.getByRole("button", { name: "Add note", exact: true })).toBeEnabled();
  await memory.getByRole("button", { name: "Add note", exact: true }).click();
  await memory.getByRole("combobox", { name: "Note chapter", exact: true }).fill("preferences");
  await memory.getByRole("textbox", { name: "Note section", exact: true }).fill("Workflow");
  const note = await memory.getByRole("textbox", { name: "Note text", exact: true });
  await note.fill("API_KEY=sk-12345678901234567890");
  await memory.getByRole("button", { name: "Save note", exact: true }).click();
  await expect(memory.getByRole("alert")).toContainText("refused: looks like a credential");
  await expect(note).toHaveValue("API_KEY=sk-12345678901234567890");
  await note.fill("Use quasar imports");
  await memory.getByRole("button", { name: "Save note", exact: true }).click();
  await expect(memory.getByRole("list", { name: "Workflow notes" })).toContainText("Use quasar imports");
  await memory.getByRole("button", { name: "Edit note Use quasar imports", exact: true }).click();
  await memory.getByRole("textbox", { name: "Edit note Use quasar imports", exact: true }).fill("Use quasar imports in tests");
  await memory.getByRole("button", { name: "Save", exact: true }).click();
  await expect(memory.getByRole("list", { name: "Workflow notes" })).toContainText("Use quasar imports in tests");
  await memory.getByRole("button", { name: "Delete note Use quasar imports in tests", exact: true }).click();
  await expect(memory.getByRole("button", { name: "Delete note Use quasar imports in tests", exact: true })).toHaveCount(0);
  await memory.getByRole("button", { name: /^Recent changes/ }).click();
  await expect(memory.getByRole("list", { name: "Recent memory changes" })).toBeVisible();
  await memory.getByRole("button", { name: /^Undo / }).first().click();
  await expect(memory.getByRole("list", { name: "Workflow notes" })).toContainText("Use quasar imports in tests");
  await memory.getByRole("searchbox", { name: "Search memory", exact: true }).fill("");
  await memory.getByRole("button", { name: "This project", exact: true }).click();
  await expect(memory.getByRole("button", { name: /^Decisions / })).toBeVisible();
  await expect(memory.getByRole("button", { name: /^Preferences .*How you work$/ })).toHaveCount(0);
  await memory.getByRole("button", { name: "Appendices", exact: true }).click();
  await expect(memory.getByRole("button", { name: "Appendix · Debug session", exact: false })).toBeVisible();
  await expect(memory.getByRole("button", { name: /^Preferences .*How you work$/ })).toHaveCount(0);
  await memory.getByRole("button", { name: /^Recent changes / }).click();
  await expect(memory.getByRole("list", { name: "Recent memory changes" })).toContainText("Undo");
});

test("Settings saves the Memory block, and a chapter switches to one column on a phone", async ({ page }) => {
  const { base } = ctx as NonNullable<typeof ctx>;
  await page.goto(`${base}/?settings=memory`);
  const settings = page.getByRole("dialog", { name: "Settings", exact: true });
  await expect(settings).toBeVisible();
  const section = settings.getByRole("tabpanel", { name: "Memory" });
  await expect(section.getByRole("switch", { name: "Use shared memory" })).toBeChecked();
  await expect(section.getByRole("textbox", { name: "Memory book folder", exact: true })).toHaveValue((ctx as NonNullable<typeof ctx>).book);
  await section.getByRole("textbox", { name: "Memory book folder", exact: true }).fill(`${(ctx as NonNullable<typeof ctx>).book}-moved`);
  await settings.getByRole("button", { name: "Save", exact: true }).click();
  await expect(settings.getByRole("status").filter({ hasText: "Saved." }).last()).toContainText("Saved.");
  expect(readFileSync((ctx as NonNullable<typeof ctx>).configFile, "utf8")).toContain("-moved");
  // The folder the server reads now follows the save, without the dialog being opened again.
  await expect(section.getByText(`${(ctx as NonNullable<typeof ctx>).book}-moved`, { exact: true })).toBeVisible();
  await page.request.put(`${base}/api/settings`, { data: { memoryDir: (ctx as NonNullable<typeof ctx>).book } });
  await settings.getByRole("button", { name: "Open memory", exact: true }).click();
  const memory = dialog(page);
  await expect(memory).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await memory.getByRole("button", { name: "All", exact: true }).click();
  await memory.getByRole("button", { name: /^Preferences .*How you work$/ }).click();
  await expect(memory.getByRole("button", { name: "All chapters", exact: true })).toBeVisible();
  await expect(memory.getByRole("complementary", { name: "Memory chapters" })).toBeHidden();
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  expect(overflow).toBeLessThanOrEqual(1);
  await memory.getByRole("button", { name: "All chapters", exact: true }).click();
  await expect(memory.getByRole("complementary", { name: "Memory chapters" })).toBeVisible();
});
