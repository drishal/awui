// The blocked-.envrc prompt: a project whose direnv file was never allowed shows the
// allow row above the chat's composer, and Allow clears it (writes the user's direnv
// consent, as `direnv allow` does). Skipped where the test machine has no direnv.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { newChat, sendAndWait, signInAndOpen } from "./helpers.js";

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
  // The loaded environment is an indicator at the top of the composer's status stack, above the todos.
  const row = page.getByTestId("direnv-row");
  await expect(row).toBeVisible();
  await expect(row).toContainText("direnv");
  await expect(row).toContainText(".envrc");
});

test("the direnv pill and the git pill are one family", async ({ page }) => {
  // A repository, so both pills stand above the composer: the environment at the top of the dock, git at its base.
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
  await expect(page.getByTestId("direnv-row")).toBeVisible();
  await expect(page.getByTestId("git-row")).toBeVisible();
  const box = async (sel: string) => {
    const at = await page.locator(sel).first().boundingBox();
    expect(at).not.toBeNull();
    return at as NonNullable<typeof at>;
  };
  const env = await box('[data-testid="direnv-row"]');
  const gitPill = await box('[data-testid="git-row"]');
  // One family: the same left and right edge and the same height...
  expect(Math.abs(env.x - gitPill.x)).toBeLessThanOrEqual(0.5);
  expect(Math.abs(env.width - gitPill.width)).toBeLessThanOrEqual(0.5);
  expect(env.height).toBe(gitPill.height);
  // ...and the composer card's own edges, since the pair is the column's last rows.
  const card = await box(".composer-card");
  expect(Math.abs(env.x - card.x)).toBeLessThanOrEqual(1);
  expect(Math.abs(env.width - card.width)).toBeLessThanOrEqual(1);
});

test("the dock's cards stack with one gap, each with its own radius and face", async ({ page }) => {
  // The dock with all three units showing: the environment, a run's Todos, and git. Each is its own card, so
  // nothing is inset in a shared frame and no corner is squared off.
  const project = path.join(process.env.AWUI_E2E_ROOT as string, "direnvtodos");
  mkdirSync(project, { recursive: true });
  const git = (...args: string[]) => execFileSync("git", args, { cwd: project, stdio: "ignore" });
  git("init", "-q", "-b", "main");
  git("config", "user.name", "E2E");
  git("config", "user.email", "e2e@example.com");
  writeFileSync(path.join(project, "readme.md"), "# Stacked cards\n");
  git("add", "-A");
  git("commit", "-qm", "first");
  writeFileSync(path.join(project, ".envrc"), "export AWUI_E2E_ENVRC=on\n");
  // Allowed up front, so the row is in the dock on its first reading (this test is about the cards' geometry).
  execFileSync("direnv", ["allow"], { cwd: project });
  await signInAndOpen(page, "direnvtodos");
  await newChat(page);
  await sendAndWait(page, "make a todo list");
  const stack = page.getByTestId("status-stack");
  await expect(page.getByTestId("direnv-row")).toBeVisible();
  await expect(stack.getByRole("button", { name: /^Todos/ })).toBeVisible();
  await expect(page.getByTestId("git-row")).toBeVisible();
  // The dock grows in on the Collapse: measure its resting layout, not a frame of that grow.
  await expect(stack.locator(".collapse").first()).toHaveClass(/is-settled/);

  const facts = await page.evaluate(() => {
    const corners = (el: Element) => {
      const parts = getComputedStyle(el).borderRadius.split("/")[0]!.trim().split(/\s+/).map(parseFloat);
      const [a, b = a, c = a, d = b] = parts;
      return [a, b, c, d];
    };
    const box = (el: Element) => {
      const r = el.getBoundingClientRect();
      return { top: r.top, bottom: r.bottom, height: r.height, left: r.left, width: r.width };
    };
    const direnv = document.querySelector('[data-testid="direnv-row"]') as Element;
    const todos = [...document.querySelectorAll(".status-stack .stack-group")].find((el) => el.querySelector(".stack-group-head")?.textContent?.startsWith("Todos")) as Element;
    const lane = document.querySelector('[data-testid="git-row"]') as Element;
    const prompt = document.querySelector(".composer-card") as Element;
    const dock = document.querySelector(".status-stack") as Element;
    const wrap = direnv.parentElement as Element;
    const card = (el: Element) => ({ ...box(el), corners: corners(el), edge: getComputedStyle(el).borderTopWidth, face: getComputedStyle(el).backgroundColor });
    return {
      direnv: { ...card(direnv), face: getComputedStyle(direnv).backgroundColor, clip: getComputedStyle(direnv).backgroundClip },
      todos: card(todos),
      lane: card(lane),
      prompt: box(prompt),
      dock: { frame: getComputedStyle(dock).borderTopWidth, face: getComputedStyle(dock).backgroundColor },
      wrap: { frame: getComputedStyle(wrap).borderTopWidth, face: getComputedStyle(wrap).backgroundColor },
    };
  });

  // Each card is its own rounded surface with a hairline and a face of its own — a group folded to its head
  // included, since that head is the whole card.
  for (const card of [facts.direnv, facts.todos, facts.lane]) {
    expect(card.edge).toBe("1px");
    expect(card.face).not.toBe("rgba(0, 0, 0, 0)");
    for (const corner of card.corners) expect(corner).toBeGreaterThan(0);
  }
  // One height for the family: the folded Todos card is the git lane's 32px, not a shorter label between rows.
  expect(facts.lane.height).toBe(32);
  expect(facts.todos.height).toBe(facts.lane.height);
  // The stack, and the row's wrapper, are layout only: the frame and the face belong to the cards.
  expect(facts.dock.frame).toBe("0px");
  expect(facts.dock.face).toBe("rgba(0, 0, 0, 0)");
  expect(facts.wrap.frame).toBe("0px");
  expect(facts.wrap.face).toBe("rgba(0, 0, 0, 0)");
  // The environment's tint is its own face, drawn to its own radius rather than inset in a parent frame.
  expect(facts.direnv.face).not.toBe("rgba(0, 0, 0, 0)");
  expect(facts.direnv.clip).toBe("border-box");
  // One gap between the cards and one between the last card and the prompt (a pixel of rounding allowed).
  const gaps = [
    ["direnv to Todos", facts.todos.top - facts.direnv.bottom],
    ["Todos to git", facts.lane.top - facts.todos.bottom],
    ["git to the prompt", facts.prompt.top - facts.lane.bottom],
  ] as const;
  for (const [what, gap] of gaps) expect(Math.abs(gap - 6), what).toBeLessThanOrEqual(1);
});

test("a project without an .envrc shows no direnv row", async ({ page }) => {
  const project = path.join(process.env.AWUI_E2E_ROOT as string, "noenvrc");
  mkdirSync(project, { recursive: true });
  await signInAndOpen(page, "noenvrc");
  await newChat(page);
  await sendAndWait(page, "hello");
  await expect(page.getByTestId("direnv-row")).toHaveCount(0);
});
