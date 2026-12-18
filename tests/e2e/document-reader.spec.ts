// End-to-end reading beside a real conversation. The file is a real project file,
// not injected HTML waiting as a fake DOM, so the original list/read security is exercised.
import { rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { openChat, signInAndOpen } from "./helpers.js";

test("a project Markdown document opens beside chat with a real outline and source mode", async ({ page }) => {
  const dir = path.join(process.env.AWUI_E2E_ROOT as string, "alpha");
  const file = path.join(dir, "reading-guide.md");
  const body = ["# Reading guide", "", "Serve **the project**, not a transcription of it.", "", "[External documentation](https://example.com/docs)", "", "```text", "# A copied heading", "```"];
  for (let i = 0; i < 28; i++) body.push("", `## Question ${i + 1}`, "", `The answer to ${i + 1} is recorded here in this project file.`);
  writeFileSync(file, body.join("\n"));
  try {
    await signInAndOpen(page);
    await openChat(page);
    await page.getByRole("button", { name: "Read a project document", exact: true }).click();
    const reader = page.getByRole("region", { name: "Project document" });
    await expect(reader).toBeVisible();
    await reader.getByRole("searchbox", { name: "Search project documents" }).fill("reading-guide");
    const matching = reader.getByRole("listbox", { name: "Matching project documents" });
    await expect(matching).toBeVisible();
    await matching.getByRole("option", { name: "Open reading-guide.md" }).click();
    await expect(reader.locator(".document-content h1")).toHaveText("Reading guide");
    await expect(reader.locator("strong")).toHaveText("the project");
    await expect(reader.getByRole("link", { name: "External documentation" })).toHaveAttribute("rel", "noopener noreferrer nofollow");
    const outline = reader.getByRole("navigation", { name: "Document outline" });
    await expect(outline.getByRole("button", { name: "Question 20", exact: true })).toBeVisible();
    await expect(outline).not.toContainText("A copied heading");
    await outline.getByRole("button", { name: "Question 20", exact: true }).click();
    await expect(reader.locator(".document-content h2", { hasText: "Question 20" })).toBeInViewport({ ratio: 0.9 });
    await reader.locator(".document-content").evaluate(el => { el.scrollTop = 0; });
    const initial = outline.getByRole("button", { name: "Reading guide", exact: true });
    await expect(initial).toHaveCSS("border-top-left-radius", "8px");
    await expect(initial).toHaveClass("is-active");
    await outline.getByRole("button", { name: "Question 20", exact: true }).click();
    await expect.poll(() => reader.locator(".document-content h2", { hasText: "Question 20" }).evaluate(el => Math.abs(el.getBoundingClientRect().top - (document.querySelector(".document-content") as HTMLElement).getBoundingClientRect().top))).toBeLessThan(8);
    await page.mouse.move(20, 140);
    await expect(outline.getByRole("button", { name: "Question 20", exact: true })).toHaveClass("is-active");
    await expect(initial).not.toHaveClass("is-active");
    await expect(outline.getByRole("button", { name: "Question 20", exact: true })).toHaveCSS("border-top-left-radius", "8px");
    await reader.getByRole("button", { name: "Source", exact: true }).click();
    await expect(reader.locator(".document-source")).toContainText("# Reading guide");
    await expect(reader.locator(".document-source")).toContainText("## Question 20");
    await reader.getByRole("button", { name: "Preview", exact: true }).click();
    await reader.getByRole("button", { name: "Close document" }).click();
    await expect(reader).toHaveCount(0);
  } finally {
    rmSync(file, { force: true });
  }
});

test("no matching listed document is explained and an outside file is refused", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByRole("button", { name: "Read a project document", exact: true }).click();
  const reader = page.getByRole("region", { name: "Project document" });
  const search = reader.getByRole("searchbox", { name: "Search project documents" });
  await search.fill("does-not-exist-anywhere.md");
  await expect(reader.getByRole("listbox", { name: "Matching project documents" })).toHaveCount(0);
  await reader.getByRole("button", { name: "Close document" }).click();
  const denied = await page.evaluate(async () => {
    const raw = location.hash.slice(1);
    const match = /(?:^|&)chat=([^&]+)/.exec(raw);
    if (!match?.[1]) return null;
    const snapshot = await fetch(`/api/chats/${encodeURIComponent(match[1])}`).then(r => r.json()) as { workspace: { id: string } };
    const response = await fetch(`/api/workspaces/${encodeURIComponent(snapshot.workspace.id)}/file?path=../../../../etc/passwd`);
    return response.status;
  });
  expect(denied === 403 || denied === 404).toBe(true);
});

test.describe("project reading on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  test("the native chat menu opens a full-width bounded reader and returns to chat", async ({ page }) => {
    await signInAndOpen(page);
    await openChat(page);
    await page.getByRole("button", { name: "Chat actions", exact: true }).click();
    await page.getByRole("menuitem", { name: "Read a project document", exact: true }).click();
    const reader = page.getByRole("region", { name: "Project document" });
    await expect(reader).toBeVisible();
    // Measured once it has landed: it arrives on the spring, and a frame of that drift is not its width.
    await expect.poll(async () => Math.round((await reader.boundingBox())?.width ?? 0)).toBe(390);
    await reader.getByRole("button", { name: "Close document" }).click();
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
  });
});
