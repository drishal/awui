import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { newChat, sendAndWait, signInAndOpen } from "./helpers.js";

/** Open a finished turn's "Worked for …" fold. */
async function openFold(page: Page) {
  const toggle = page.getByTestId("process-toggle").last();
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
}

test("an MCP-like call shows its arguments and its JSON result as folding trees", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "showcase");
  await openFold(page);
  const row = page.locator('[data-testid="tool-row"][data-tool="mcp__tracker__triage_ticket"]');
  await row.getByRole("button").first().click();
  const input = row.getByRole("tree", { name: "Input as JSON" });
  await expect(input.getByText("labels", { exact: true })).toBeVisible();
  await expect(input.locator(".tk-key", { hasText: "filter" })).toBeVisible();
  const output = row.getByRole("tree", { name: "Output as JSON" });
  // Two levels are open: the items array lists its objects, still folded, so no title shows yet.
  const items = output.getByRole("button", { name: "items, [2]" });
  await expect(output.getByRole("button", { name: "0, {4}" })).toBeVisible();
  await expect(output.getByText('"Listen ignores the host"')).toHaveCount(0);
  await output.getByRole("button", { name: "0, {4}" }).click();
  await expect(output.getByText('"Listen ignores the host"')).toBeVisible();
  // A fold toggles: the items array closes and its rows go.
  await items.click();
  await expect(output.getByRole("button", { name: "0, {4}" })).toHaveCount(0);
  await items.click();
  await expect(output.getByRole("button", { name: "0, {4}" })).toBeVisible();
  // The raw text stays reachable: Copy hands back the JSON, not the drawn tree.
  await expect(output.getByRole("button", { name: /Copy JSON/ })).toBeAttached();
});

test("resting on a file's path shows its first lines, and a click still opens the viewer", async ({ page }) => {
  const dir = path.join(process.env.AWUI_E2E_ROOT as string, "alpha", "src");
  mkdirSync(dir, { recursive: true });
  const lines = Array.from({ length: 30 }, (_, i) => `export const value${i + 1} = ${i + 1};`);
  writeFileSync(path.join(dir, "net.ts"), `// preview probe\n${lines.join("\n")}\n`);
  try {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "showcase");
    await openFold(page);
    const row = page.locator('[data-testid="tool-row"][data-tool="read"]');
    await row.getByRole("button").first().click();
    // Hover once the panel has grown: while it grows the chat scrolls to keep its end in view, moving the link from under the pointer.
    await expect(row.locator(".collapse.is-settled").first()).toBeAttached();
    const link = row.getByRole("button", { name: "src/net.ts", exact: true });
    await link.hover();
    const card = page.getByRole("tooltip");
    await expect(card).toContainText("// preview probe");
    await expect(card).toContainText("export const value10 = 10;");
    // Only the first dozen lines, with the file's size and line count.
    await expect(card).not.toContainText("value12 =");
    await expect(card).toContainText("31 lines");
    await expect(card.locator(".tk-keyword").first()).toHaveText("export");
    await page.mouse.move(900, 20);
    await expect(card).toBeHidden();
    // The click still opens the viewer.
    await link.click();
    await expect(page.getByRole("dialog").getByText("export const value30 = 30;")).toBeVisible();
  } finally {
    rmSync(path.join(dir, "net.ts"), { force: true });
  }
});

test("a codemode script reads as one row: its calls, its source, and what it logged and returned", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "codemode");
  // The calls the script made from inside it are not rows of their own.
  await expect(page.getByTestId("tool-row")).toHaveCount(1);
  const row = page.getByTestId("tool-row").last();
  await expect(row).toHaveAttribute("data-tool", "codemode");
  await expect(row).toContainText("Searched for 1 pattern, read 2 files, ran 1 command");
  await expect(row).toContainText("4 calls · 1 failed");
  // One inner call failing is the script's fact, not its outcome: the row's own mark is not a failure.
  await expect(row).not.toHaveClass(/is-failed/);
  await row.getByRole("button").first().click();
  const calls = row.locator(".script-call");
  await expect(calls).toHaveCount(4);
  await expect(calls.nth(0)).toHaveAccessibleName(/Searched for sortSessions.*, done/);
  await expect(calls.nth(2)).toHaveAccessibleName(/, failed$/);
  await expect(calls.nth(2)).toContainText("ENOENT");
  await expect(calls.nth(3)).toHaveAccessibleName(/, stopped$/);
  // The source is coloured and folded past ten lines; Show all opens the rest.
  const source = row.locator(".script-source");
  await expect(source.locator(".tk-comment").first()).toHaveText("// Find where the session list is sorted, then check its tests");
  await expect(source).not.toContainText("return [summary");
  await row.getByRole("button", { name: "Show all 13 lines" }).click();
  await expect(source).toContainText("return [summary");
  // Pi's report header is gone; the log and the two returned values are their own sections.
  await expect(row.locator(".tool-card")).not.toContainText("Wall time");
  await expect(row.locator(".script-console")).toHaveText("matches: 1");
  await expect(row.getByRole("tree", { name: "Returned value as JSON" })).toBeVisible();
  await expect(row.locator(".script-part")).toHaveText(["1 of 2", "2 of 2"]);
  // A reload reads the stored transcript the same way.
  await page.reload();
  const again = page.getByTestId("tool-row").last();
  await expect(again).toContainText("4 calls · 1 failed");
});

test("omp's eval cells read as what they did: a title or their steps, the files and hunks they showed, and an error of their own", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "evalcells");
  await openFold(page);
  const rows = page.getByTestId("tool-row");
  await expect(rows).toHaveCount(3);
  // omp's own title for a cell is its row's; a cell without one is named by the calls it made.
  await expect(rows.nth(0)).toContainText("Draft selective commit");
  await expect(rows.nth(1)).toContainText("Made 4 calls: commit.take, commit.show ×2, commit.commit");
  await expect(rows.nth(2)).toContainText("Check the page");

  // The untitled one: its steps, Python as Python, the listing as rows, each shown file as a diff, the value as a tree.
  const commit = rows.nth(1);
  await commit.getByRole("button").first().click();
  await expect(commit.locator(".script-call")).toHaveCount(4);
  await expect(commit.locator(".script-call").nth(0)).toHaveAccessibleName("Ran commit.take(**), done");
  await expect(commit.locator(".script-source .tk-comment").first()).toHaveText("# d is still the draft from the cell before");
  const files = commit.getByRole("list", { name: "Files" }).getByRole("listitem");
  await expect(files).toHaveCount(3);
  await expect(files.nth(1)).toContainText("src/app.ts");
  await expect(files.nth(1).getByRole("img", { name: "selected", exact: true })).toBeVisible();
  const diffs = commit.getByRole("table", { name: "Changes" });
  await expect(diffs).toHaveCount(2);
  await expect(diffs.nth(0)).toContainText("const port = Number(process.env.PORT ?? 3000);");
  await expect(commit.getByRole("tree", { name: "Shown value as JSON" })).toBeVisible();
  await expect(commit.locator(".script-output")).not.toContainText("hunk 1");
  await expect(commit.getByText("Returned", { exact: true })).toHaveCount(0);

  // The failed one: what it printed first stays output, and the error is a section of its own.
  const browser = rows.nth(2);
  await expect(browser).toHaveClass(/is-failed/);
  await browser.getByRole("button").first().click();
  await expect(browser.locator(".script-output")).toContainText("awui");
  await expect(browser.locator(".io-text.is-error")).toContainText("ToolError: No element matches");

  // A reload reads the stored transcript the same way.
  await page.reload();
  await openFold(page);
  await expect(page.getByTestId("tool-row").nth(0)).toContainText("Draft selective commit");
  await expect(page.getByTestId("tool-row").nth(1)).toContainText("Made 4 calls: commit.take, commit.show ×2, commit.commit");
});
