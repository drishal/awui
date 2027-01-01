// The first-run screens: the agents found here, a sign-in, the sidebar and the theme, saved together. The native server
// decides when they open and runs the logins (crates/awui-http/tests/setup.rs); here those routes are answered by the test.
import { expect, type Page } from "@playwright/test";
import { isolatedTest as test } from "./isolated-fixture.js";

interface Agent { installed: boolean; installPage?: string; signIn?: string; signInPage?: string; signInFailed?: true }

/** A new install with these agents; answers what was posted to /api/setup and what was saved to Settings. */
async function firstRun(page: Page, agents: Record<string, Agent>, missing: string[] = []) {
  const asked: { status: string[]; saved: Record<string, unknown>[] } = { status: [], saved: [] };
  let pending = true;
  await page.route("**/api/bootstrap", async (route) => {
    const response = await route.fetch();
    const body = (await response.json()) as { harnesses: { id: string; available: boolean; reason: string | null }[] };
    body.harnesses = body.harnesses.map((h) => (missing.includes(h.id) ? { ...h, available: false, reason: `${h.id} was not found` } : h));
    await route.fulfill({ response, json: { ...body, ...(pending ? { setup: "pending" } : {}) } });
  });
  // The page asks about an agent that cannot start by itself; only a person's "Check again" finds it here.
  await page.route("**/api/harnesses/*/*", async (route) => {
    const [, id, what] = /harnesses\/([^/]+)\/(\w+)/.exec(route.request().url())!;
    if (what === "check") missing = missing.filter((x) => x !== id);
    const response = await route.fetch();
    if (what !== "status" || !missing.includes(id!)) return route.fulfill({ response });
    await route.fulfill({ response, json: { ...((await response.json()) as object), available: false, reason: `${id} was not found` } });
  });
  await page.route("**/api/setup**", async (route) => {
    const request = route.request();
    const login = /agents\/([^/]+)\/sign-in/.exec(request.url())?.[1];
    if (login) {
      if (request.method() === "DELETE") agents[login] = { ...agents[login]!, signIn: "out", signInPage: undefined };
      else agents[login] = { ...agents[login]!, signIn: "waiting", signInPage: "https://example.com/login" };
    } else if (request.method() === "POST") {
      asked.status.push((request.postDataJSON() as { status: string }).status);
      pending = false;
    }
    await route.fulfill({ status: login && request.method() === "POST" ? 202 : 200, json: { pending, agents } });
  });
  await page.route("**/api/settings", async (route) => {
    if (route.request().method() !== "PUT") return route.fallback();
    const patch = route.request().postDataJSON() as Record<string, unknown>;
    asked.saved.push(patch);
    // The fixture server has no config.yml to write to: what it would say after saving.
    await route.fulfill({ json: { editable: true, writable: true, values: { theme: patch.theme, sidebarLayout: patch.sidebarLayout }, restartPending: [] } });
  });
  await page.goto("/");
  return asked;
}

const dialog = (page: Page) => page.getByRole("dialog", { name: /agents do you use|like to work/ });

test("a new install picks its agents, its sidebar and its theme, and lands in awui", async ({ page }) => {
  const asked = await firstRun(page, { fake: { installed: true }, "fake-b": { installed: true }, opencode: { installed: false, installPage: "https://opencode.ai" } }, ["opencode"]);
  const setup = dialog(page);
  await expect(setup.getByRole("heading", { name: "Which agents do you use?" })).toBeVisible();
  const found = setup.getByRole("list", { name: "Agents on this computer" });
  await expect(found.getByRole("switch")).toHaveCount(2);
  await expect(found.getByText("Starts first")).toBeVisible();

  // The one that is missing waits behind a fold, with where to get it.
  await expect(setup.getByRole("link", { name: /^Get / })).toBeHidden();
  await setup.getByRole("button", { name: "1 more agent awui works with" }).click();
  await expect(setup.getByRole("link", { name: /^Get / })).toHaveAttribute("href", "https://opencode.ai");

  // One always stays on.
  const [first, second] = [found.getByRole("switch").first(), found.getByRole("switch").nth(1)];
  await second.uncheck();
  await expect(first).toBeDisabled();
  // There is no way out of a first run by accident.
  await page.keyboard.press("Escape");
  await expect(setup).toBeVisible();

  await setup.getByRole("button", { name: "Continue" }).click();
  await expect(setup.getByRole("heading", { name: "How would you like to work?" })).toBeFocused();
  await expect(setup.getByRole("radio", { name: "By agent" })).toBeChecked();
  await setup.getByRole("radio", { name: "One inbox" }).check();
  // A theme shows at once, before it is saved.
  await setup.getByRole("radio", { name: "Light", exact: true }).check();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await setup.getByRole("radio", { name: "Dark", exact: true }).check();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");

  // Back keeps every answer.
  await setup.getByRole("button", { name: "Back" }).click();
  await expect(second).not.toBeChecked();
  await setup.getByRole("button", { name: "Continue" }).click();
  await expect(setup.getByRole("radio", { name: "One inbox" })).toBeChecked();
  await setup.getByRole("button", { name: "Open awui" }).click();
  await expect(setup).toHaveCount(0);

  expect(asked.saved).toEqual([{ harnessesOff: ["fake-b"], sidebarLayout: "inbox", theme: "dark" }]);
  expect(asked.status).toEqual(["completed"]);
  await expect(page.locator(".sidebar").getByRole("button", { name: "New chat" }).first()).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
});

test("an agent signs in through its own page, and a broken one says why", async ({ page }) => {
  const agents: Record<string, Agent> = { fake: { installed: true, signIn: "out" }, "fake-b": { installed: true, signIn: "in" }, opencode: { installed: true } };
  await firstRun(page, agents, ["opencode"]);
  const setup = dialog(page);
  await expect(setup.getByText("Installed, not signed in")).toBeVisible();
  await expect(setup.getByText("Didn't start: opencode was not found")).toBeVisible();
  await expect(setup.getByRole("button", { name: /^Try .* again$/ })).toBeVisible();

  await setup.getByRole("button", { name: /^Sign in to / }).click();
  await expect(setup.getByText("Finish signing in in your browser")).toBeVisible();
  // A phone has no room for the buttons beside the words: they go under them, and the words stay whole.
  const size = page.viewportSize()!;
  await page.setViewportSize({ width: 390, height: 780 });
  const [words, cancel] = [await setup.getByText("Finish signing in in your browser").boundingBox(), await setup.getByRole("button", { name: /^Cancel signing in/ }).boundingBox()];
  expect(cancel!.y).toBeGreaterThanOrEqual(words!.y + words!.height);
  if (process.env.SETUP_SHOT) await page.screenshot({ path: process.env.SETUP_SHOT });
  await page.setViewportSize(size);
  await expect(setup.getByRole("link", { name: "Open the page" })).toHaveAttribute("href", "https://example.com/login");
  await setup.getByRole("button", { name: /^Cancel signing in/ }).click();
  await setup.getByRole("button", { name: /^Sign in to / }).click();
  // The page notices by itself once the login is done.
  agents.fake = { installed: true, signIn: "in" };
  await expect(setup.getByText(/Signed in$/)).toHaveCount(2);
});

test("skipping changes nothing and is not asked twice", async ({ page }) => {
  const asked = await firstRun(page, { fake: { installed: true }, "fake-b": { installed: true }, opencode: { installed: true } });
  await dialog(page).getByRole("button", { name: "Skip setup" }).click();
  await expect(dialog(page)).toHaveCount(0);
  expect(asked).toEqual({ status: ["skipped"], saved: [] });
  await page.reload();
  await expect(page.locator(".sidebar").getByRole("button", { name: "New chat" }).first()).toBeVisible();
  await expect(dialog(page)).toHaveCount(0);
});

test("with no agent here, it says so and looks again", async ({ page }) => {
  const none = { installed: false, installPage: "https://example.com/get" };
  await firstRun(page, { fake: none, "fake-b": none, opencode: none }, ["fake", "fake-b", "opencode"]);
  const setup = dialog(page);
  await expect(setup.getByText(/found none yet/)).toBeVisible();
  await expect(setup.getByRole("link", { name: /^Get / })).toHaveCount(3);
  // The checks are the real server's, which has them.
  await setup.getByRole("button", { name: "Check again" }).click();
  await expect(setup.getByRole("list", { name: "Agents on this computer" }).getByRole("switch").first()).toBeVisible();
});
