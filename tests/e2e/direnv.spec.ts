// The blocked-.envrc prompt: a project whose direnv file was never allowed shows the
// allow row above the chat's composer, and Allow clears it (writes the user's direnv
// consent, as `direnv allow` does). Skipped where the test machine has no direnv.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { newChat, openIsland, sendAndWait, signInAndOpen } from "./helpers.js";

const HAS_DIRENV = (() => {
  try {
    execFileSync("direnv", ["version"], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
})();

test.skip(!HAS_DIRENV, "no direnv on this machine");

test("a blocked .envrc offers an allow prompt above the composer", async ({ page }) => {
  const project = path.join(process.env.AWUI_E2E_ROOT as string, "withenvrc");
  mkdirSync(project, { recursive: true });
  writeFileSync(path.join(project, ".envrc"), "export AWUI_E2E_ENVRC=on\n");
  await signInAndOpen(page, "withenvrc");
  await newChat(page);
  // The hero needs one turn before the chat's composer (and its note) exists.
  await sendAndWait(page, "hello");
  const note = page.getByTestId("direnv-note");
  await expect(note).toBeVisible();
  await expect(note).toContainText(".envrc");
  await page.getByTestId("direnv-allow").click();
  await expect(note).toHaveCount(0);
});

test("an allowed .envrc shows no prompt", async ({ page }) => {
  const project = path.join(process.env.AWUI_E2E_ROOT as string, "withenvrc");
  mkdirSync(project, { recursive: true });
  writeFileSync(path.join(project, ".envrc"), "export AWUI_E2E_ENVRC=on\n");
  execFileSync("direnv", ["allow"], { cwd: project });
  await signInAndOpen(page, "withenvrc");
  await newChat(page);
  await sendAndWait(page, "hello");
  await expect(page.getByTestId("direnv-note")).toHaveCount(0);
  // The loaded environment has a row in the island's Git section.
  await openIsland(page, "Git");
  const row = page.getByTestId("direnv-row");
  await expect(row).toBeVisible();
  await expect(row).toContainText("direnv");
  await expect(row).toContainText(".envrc");
});

test("the direnv row and the git panel share their edges", async ({ page }) => {
  // A repository, so the section has both rows.
  const project = path.join(process.env.AWUI_E2E_ROOT as string, "direnvgit");
  mkdirSync(project, { recursive: true });
  const git = (...args: string[]) => execFileSync("git", args, { cwd: project, stdio: "ignore" });
  git("init", "-q", "-b", "main");
  git("config", "user.name", "E2E");
  git("config", "user.email", "e2e@example.com");
  writeFileSync(path.join(project, "readme.md"), "# Direnv and git\n");
  git("add", "-A");
  git("commit", "-qm", "first");
  writeFileSync(path.join(project, ".envrc"), "export AWUI_E2E_ENVRC=on\n");
  // Allowed up front: the allow prompt arrives a beat after the chat settles, so a check for it right then raced.
  execFileSync("direnv", ["allow"], { cwd: project });
  await signInAndOpen(page, "direnvgit");
  await newChat(page);
  await sendAndWait(page, "hello");
  // One pill: the branch, with the environment as a mark in it. A press opens the section that holds both.
  await expect(page.getByTestId("git-row").getByRole("img", { name: "direnv environment loaded" })).toBeVisible();
  await expect(page.getByTestId("island-bubble")).toHaveCount(0);
  await openIsland(page, "Git");
  await expect(page.getByTestId("direnv-row")).toBeVisible();
  await expect(page.getByTestId("git-where")).toBeVisible();
  // The surface springs open: it is measured once it has landed.
  await expect(page.locator(".island")).not.toHaveClass(/is-moving/);
  const box = async (sel: string) => {
    const at = await page.locator(sel).first().boundingBox();
    expect(at).not.toBeNull();
    return at as NonNullable<typeof at>;
  };
  const env = await box('[data-testid="direnv-row"]');
  const where = await box('[data-testid="git-where"]');
  // One family: the same left and right edge.
  expect(Math.abs(env.x - where.x)).toBeLessThanOrEqual(0.5);
  expect(Math.abs(env.width - where.width)).toBeLessThanOrEqual(0.5);
});

test("a project without an .envrc shows no direnv row", async ({ page }) => {
  const project = path.join(process.env.AWUI_E2E_ROOT as string, "noenvrc");
  mkdirSync(project, { recursive: true });
  await signInAndOpen(page, "noenvrc");
  await newChat(page);
  await sendAndWait(page, "hello");
  await expect(page.getByTestId("direnv-row")).toHaveCount(0);
});
