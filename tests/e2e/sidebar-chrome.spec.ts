// Chrome checks for the compact sidebar, its filter disclosure, search, footer,
// and touch drawer. Row geometry remains sidebar-separation.spec's responsibility.
import { mkdirSync } from "node:fs";
import path from "node:path";
import { expect, test, type Locator } from "@playwright/test";
import { newChat, send, sendAndWait, showAllProjects, showSidebar, signInAndOpen, useProjectsView } from "./helpers.js";
import { isolatedTest } from "./isolated-fixture.js";


/**
 * Set the rail's width and wait for the width itself *and* the narrow field's own mode. A ResizeObserver sets
 * `data-narrow-field` a frame behind the box, and the attribute changes the input's floor and the view switch's
 * chevron: measuring at the box's width alone read 1–2px off at the 236px floor in whole-file runs.
 */
async function railWidth(page: import("@playwright/test").Page, sidebar: Locator, width: number): Promise<void> {
  await page.locator(".app").evaluate((el, next) => (el as HTMLElement).style.setProperty("--sidebar-w", `${next}px`), width);
  await expect.poll(async () => Math.round((await sidebar.boundingBox())!.width)).toBe(width);
  // 256px is the field's own floor (Sidebar.tsx's TIGHT_FIELD): below it the field asks in one word.
  await expect.poll(() => sidebar.evaluate((el) => el.hasAttribute("data-narrow-field"))).toBe(width < 256);
}
async function painted(page: import("@playwright/test").Page, token: string): Promise<string> {
  return page.evaluate((name) => {
    const canvas = document.createElement("canvas").getContext("2d") as CanvasRenderingContext2D;
    const probe = document.createElement("span");
    probe.style.color = getComputedStyle(document.documentElement).getPropertyValue(name);
    document.body.append(probe);
    canvas.fillStyle = getComputedStyle(probe).color;
    probe.remove();
    canvas.fillRect(0, 0, 1, 1);
    const [r, g, b] = canvas.getImageData(0, 0, 1, 1).data;
    return `rgb(${r}, ${g}, ${b})`;
  }, token);
}

/**
 * WCAG contrast of two painted colours, so a pair is held to a ratio rather than to a hex. Both go through a
 * canvas first: a `color-mix()` resolves to `oklab()` (or `color(srgb …)`) in this browser, which is not an
 * `rgb()` triple to parse by hand.
 */
function contrastOf(page: import("@playwright/test").Page, one: string, other: string): Promise<number> {
  return page.evaluate(
    ([a, b]) => {
      const ctx = document.createElement("canvas").getContext("2d") as CanvasRenderingContext2D;
      const rgb = (colour: string) => {
        ctx.fillStyle = "#000";
        ctx.fillStyle = colour;
        ctx.fillRect(0, 0, 1, 1);
        const [r, g, blue] = ctx.getImageData(0, 0, 1, 1).data as Uint8ClampedArray;
        return [r as number, g as number, blue as number] as const;
      };
      const luminance = ([r, g, b]: readonly [number, number, number]) => {
        const channel = (value: number) => {
          const s = value / 255;
          return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
        };
        return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
      };
      const [hi, lo] = [luminance(rgb(a)), luminance(rgb(b))].sort((x, y) => y - x) as [number, number];
      return (hi + 0.05) / (lo + 0.05);
    },
    [one, other] as const,
  );
}

test("the two-row head and footer keep the controls on the new chrome", async ({ page }) => {
  // Other specs create rooms on the shared server; this geometry check starts empty.
  await page.route("**/api/rooms", (route) => route.fulfill({ contentType: "application/json", body: "[]" }));
  await signInAndOpen(page);
  const sidebar = page.locator(".sidebar");
  const head = await sidebar.locator(".sidebar-head").boundingBox();
  const search = await sidebar.getByRole("searchbox", { name: "Search sessions" }).boundingBox();
  expect(head!.height).toBeLessThanOrEqual(36);
  expect(search!.y - head!.y).toBeLessThan(50);
  await expect(sidebar.locator(".quick-filters")).toHaveCount(0);
  await expect(sidebar.getByTestId("rooms-group")).toHaveCount(0);
  await expect(sidebar.locator(".harness-row-meta")).toHaveCount(0);
  // New chat is a plus, not the pencil this app uses for rename and edit.
  const compose = sidebar.getByRole("button", { name: "New chat", exact: true });
  await expect(compose.locator("svg path")).toHaveAttribute("d", "M8 3v10M3 8h10");
  await expect(compose).toHaveAttribute("aria-keyshortcuts", "Control+N Meta+N");
  const filter = sidebar.getByRole("button", { name: "Filters", exact: true });
  expect((await filter.boundingBox())!.width).toBe(24);
  expect((await filter.boundingBox())!.height).toBe(24);
  await expect(sidebar.locator(".sidebar-footer")).toHaveCSS("height", "36px");
  await sidebar.getByRole("button", { name: "Usage", exact: true }).click();
  await expect(page.getByRole("dialog", { name: /Usage/ })).toBeVisible();
  await page.keyboard.press("Escape");
  await sidebar.getByRole("button", { name: /^Theme: / }).click();
  await expect(page.getByRole("menu", { name: "Theme" })).toBeVisible();
  await page.keyboard.press("Escape");
  await sidebar.getByRole("button", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Settings" })).toBeVisible();
});

test("a selected quick filter is one token; view and room commands stay reachable", async ({ page }) => {
  await signInAndOpen(page);
  const sidebar = page.locator(".sidebar");
  await sidebar.getByRole("button", { name: "Filters", exact: true }).click();
  await page.getByRole("radiogroup", { name: "Show" }).getByRole("radio", { name: /^Today/ }).click();
  await expect(sidebar.getByRole("button", { name: "Clear Today filter" })).toBeVisible();
  await expect(page.locator(".filter-view")).toBeHidden();
  await page.locator(".filter-menu").getByRole("button", { name: "New room", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "New room" })).toBeVisible();
  await page.keyboard.press("Escape");
  await sidebar.getByRole("button", { name: /^Filters/ }).click();
  await expect(page.getByRole("button", { name: "Refresh sessions", exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await sidebar.getByRole("button", { name: "Clear Today filter" }).click();
  await expect(sidebar.locator(".quick-filters")).toHaveCount(0);
  await sidebar.getByRole("button", { name: "Sidebar view: Recent" }).click();
  await expect(page.getByRole("button", { name: "Sidebar view: Recent" })).toHaveAttribute("aria-expanded", "true");
  await page.getByRole("menuitemradio", { name: "Projects", exact: true }).click();
  await expect(sidebar.getByRole("button", { name: "Sidebar view: Projects" })).toHaveAttribute("aria-expanded", "false");
  await sidebar.getByRole("button", { name: "Sidebar view: Projects" }).click();
  await page.getByRole("menuitemradio", { name: "Recent", exact: true }).click();
});

test("search has no inner shadow and Enter searches an empty local result", async ({ page }) => {
  await signInAndOpen(page);
  const search = page.getByRole("searchbox", { name: "Search sessions" });
  await search.focus();
  await expect(search).toHaveCSS("box-shadow", "none");
  await search.fill("a title that cannot match 63e75e1");
  await expect(page.locator(".search-all")).toHaveCSS("border-top-style", "none");
  await expect(page.locator(".search-all-hint")).toHaveText("↵");
  await search.press("Enter");
  await expect(page.getByRole("dialog", { name: "Browse sessions" })).toBeVisible();
});
test("search chrome fits every supported width in either view, with or without a query", async ({ page }) => {
  await page.setViewportSize({ width: 1360, height: 900 });
  await signInAndOpen(page);
  const sidebar = page.locator(".sidebar");
  const measure = async () => {
    const width = await page.locator(".app").evaluate((el) => Number.parseFloat(getComputedStyle(el).getPropertyValue("--sidebar-w")));
    const field = (await sidebar.locator(".search-field").boundingBox())!;
    const filter = (await sidebar.locator(".filter-chip").boundingBox())!;
    expect(filter.x + filter.width, `filter stays inside a ${width}px field`).toBeLessThanOrEqual(field.x + field.width - 3.5);
    expect(Math.abs(filter.x + filter.width - (field.x + field.width - 4)), `filter's 4px inset stays within a fractional pixel at ${width}px`).toBeLessThanOrEqual(0.5);
    return filter.x;
  };
  for (const width of [236, 240, 292, 560]) {
    await railWidth(page, sidebar, width);
    const recent = await measure();
    await sidebar.getByRole("searchbox", { name: "Search sessions" }).fill("needle");
    expect(await measure(), "a query does not move the filter").toBe(recent);
    await sidebar.getByRole("button", { name: "Sidebar view: Recent" }).click();
    await page.getByRole("menuitemradio", { name: "Projects", exact: true }).click();
    expect(await measure(), "Projects has the same filter position").toBe(recent);
    await sidebar.getByRole("searchbox", { name: "Search sessions" }).fill("");
    expect(await measure(), "clearing the query does not move the filter").toBe(recent);
    await sidebar.getByRole("button", { name: "Sidebar view: Projects" }).click();
    await page.getByRole("menuitemradio", { name: "Recent", exact: true }).click();
  }
});

test("the view control keeps its name and target at the narrowest supported width", async ({ page }) => {
  await page.setViewportSize({ width: 1360, height: 900 });
  await signInAndOpen(page);
  const sidebar = page.locator(".sidebar");
  await railWidth(page, sidebar, 236);
  const view = sidebar.getByRole("button", { name: "Sidebar view: Recent" });
  const box = (await view.boundingBox())!;
  expect(box.width, "the control keeps a real target").toBeGreaterThanOrEqual(44);
  const label = view.locator("span");
  expect((await label.boundingBox())!.width, "Recent never collapses to a bare chevron").toBeGreaterThan(18);
  await expect(label).toHaveText("Recent");
  // A Range reads the text's real width, where `scrollWidth`/`clientWidth` round to whole pixels: a 46.234px
  // "Projects" inside a 46px box read green on the rounded metrics while the word was drawn as "Projec…".
  const ink = (label: Locator) =>
    label.evaluate((el) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      const chevron = (el.parentElement as HTMLElement).querySelector(":scope > svg") as SVGElement;
      return { right: range.getBoundingClientRect().right, box: el.getBoundingClientRect().right, chevron: chevron.getBoundingClientRect().left };
    });
  const fits = (label: Locator, name: string) =>
    expect.poll(async () => {
      const { right, box, chevron } = await ink(label);
      expect(chevron - right, "the chevron keeps 2px of air after the word").toBeGreaterThanOrEqual(1.95);
      return box - right;
    }, `${name} ends inside its box, not ellipsised`).toBeGreaterThanOrEqual(-0.05);
  await fits(label, "Recent");
  const input = sidebar.getByRole("searchbox", { name: "Search sessions" });
  expect((await input.boundingBox())!.width, "the placeholder keeps room beside it").toBeGreaterThanOrEqual(80);
  await view.click();
  await page.getByRole("menuitemradio", { name: "Projects", exact: true }).click();
  const projects = sidebar.getByRole("button", { name: "Sidebar view: Projects" }).locator("span").first();
  await expect(projects).toHaveText("Projects");
  await fits(projects, "Projects");
  const control = sidebar.locator(".sidebar-view-control");
  expect(await control.evaluate((el) => getComputedStyle(el).flexGrow === "0" && getComputedStyle(el).flexShrink === "0"), "the view control never shrinks; the input yields").toBe(true);
  await page.evaluate(() => document.documentElement.dataset.sidebar = "compact");
  await expect(sidebar).toBeVisible();
  await fits(projects, "compact Projects");
  // Density compact is a supported setting on the default style: its airy panel is one width narrower, and
  // its input floor must give way to the label the same way.
  await page.evaluate(() => document.documentElement.dataset.density = "compact");
  await fits(projects, "density-compact Projects");
  await page.evaluate(() => document.documentElement.dataset.density = "");
  await expect(sidebar.locator(".filter-chip")).toBeVisible();
});

test("under a 256px rail the field asks for a search in one word, and keeps its name", async ({ page }) => {
  // An input cannot ellipsise its placeholder: at the 236px floor "Search sessions" was drawn as
  // "Search sessi", cut mid-word. Short of the 256px the field asks in one word instead; its accessible
  // name stays the same at every width, so a screen reader hears the same search.
  await page.setViewportSize({ width: 1360, height: 900 });
  await signInAndOpen(page);
  const sidebar = page.locator(".sidebar");
  const input = sidebar.getByRole("searchbox", { name: "Search sessions" });
  const rail = (width: number) => railWidth(page, sidebar, width);
  // "Search sessions" measures 96.0px at the field's own font against a 96–97px field, which is why Chromium
  // drew it clipped; "Search" is 41.2px. The placeholder is the contract, not a fit sum: an input cannot
  // ellipsise one, so a width where the whole string no longer fits is the bug this threshold answers.
  for (const [width, placeholder] of [[236, "Search"], [255, "Search"], [256, "Search sessions"], [292, "Search sessions"]] as const) {
    await rail(width);
    await expect(input, `at ${width}px the field's own words are "${placeholder}"`).toHaveAttribute("placeholder", placeholder);
  }
  await expect(input, "the name never changes with the placeholder").toHaveAttribute("aria-label", "Search sessions");
});


test("the filter is a glyph in the field, and its popover is a short rail-wide dialog", async ({ page }) => {
  await signInAndOpen(page);
  const sidebar = page.locator(".sidebar");
  const filter = sidebar.getByRole("button", { name: "Filters", exact: true });
  // 24 px, no frame of its own: the search box is the control.
  await expect(filter).toHaveCSS("width", "24px");
  await expect(filter).toHaveCSS("border-top-width", "0px");
  await expect(filter).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  await filter.hover();
  await expect(filter).not.toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  // Its content is form controls, so it is announced as a dialog — and the role agrees this time.
  await expect(filter).toHaveAttribute("aria-haspopup", "dialog");
  await filter.click();
  const popover = page.getByRole("dialog", { name: "Filters", exact: true });
  await expect(popover).toBeVisible();
  // It ends inside the rail, not over the chat, and it is a menu's height, not a settings page's.
  const box = (await popover.boundingBox())!;
  const side = (await sidebar.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(8);
  expect(Math.round(box.x + box.width), "the popover ends inside the sidebar").toBeLessThanOrEqual(Math.round(side.x + side.width));
  expect(box.height, "a short menu, not 631px of hints").toBeLessThanOrEqual(470);
  // Every row and action is on one 32px pitch.
  for (const row of await popover.locator(".filter-row:visible").all()) {
    expect(Math.round((await row.boundingBox())!.height)).toBe(32);
  }
  for (const action of await popover.locator(".filter-actions button").all()) {
    expect(Math.round((await action.boundingBox())!.height)).toBe(32);
  }
  // No visible hint lines, no "✓ Show everything": what a toggle takes out is its tooltip and description.
  await expect(popover.locator(".filter-hint")).toHaveCount(0);
  await expect(popover.locator(".filter-clear")).toHaveCount(0);
  const sleeping = popover.getByRole("checkbox", { name: "Sleeping 0", exact: true });
  await expect(sleeping).toHaveAttribute("aria-describedby", "filter-hint-sleeping");
  await expect(sleeping.locator("..")).toHaveAttribute("title", "No run, no question, and nothing said for a day");
  // Nothing is hidden yet, so there is no Reset.
  await expect(popover.getByRole("button", { name: "Reset", exact: true })).toHaveCount(0);
  await expect(popover.locator(".filter-quick")).toHaveCSS("border-top-width", "0px");
  await expect(popover.locator(".filter-quick")).toHaveCSS("margin-top", "0px");
  await expect(popover.locator(".filter-quick")).toHaveCSS("padding-top", "0px");
  const checkbox = popover.getByRole("checkbox", { name: /Sleeping/ });
  await expect(checkbox).toHaveCSS("appearance", "none");
  await expect(checkbox).toHaveCSS("border-radius", "4px");
  await checkbox.check();
  // The fill eases in: read it once it has landed.
  const checked = { after: '""', fill: await painted(page, "--accent"), mark: await painted(page, "--accent-fg") };
  await expect
    .poll(() =>
      checkbox.evaluate((el) => ({
        after: getComputedStyle(el, "::after").content,
        fill: getComputedStyle(el).backgroundColor,
        mark: getComputedStyle(el, "::after").borderLeftColor,
      })),
    )
    .toEqual(checked);
  await checkbox.uncheck();
  // An unchecked radio is a ring, not a filled disc (Chromium rounds the declared 1.5px border to 1px).
  const radio = popover.getByRole("radio", { name: /^Running/ });
  await expect(radio).toHaveCSS("appearance", "none");
  await expect(radio).toHaveCSS("border-top-style", "solid");
  await expect(radio).toHaveCSS("border-radius", "50%");
  // Group headings share the controls' edge; view choices are no longer inside this dialog.
  await expect(popover.getByRole("group", { name: "View" })).toHaveCount(0);
  const heading = (await popover.locator(".filter-heading:visible").first().boundingBox())!;
  const control = (await popover.locator(".filter-row input:visible").first().boundingBox())!;
  expect(Math.round(heading.x)).toBe(Math.round(control.x));
  // Zero dims only its words, not the radio ring or the row's hit area.
  const zero = popover.locator('.filter-row[data-count="0"]').first();
  await expect(zero).toHaveCSS("opacity", "1");
  await expect(zero.locator(".filter-label")).toHaveCSS("color", await painted(page, "--text-2"));
  // A quick filter's radio, or a hide row's checkbox when another test's chats leave no quick filter at zero.
  await expect(zero.getByRole("radio").or(zero.getByRole("checkbox"))).toBeEnabled();
  // Actions read as plain menu rows in the second ink, not a wrapping button bar.
  await expect(popover.locator(".filter-actions")).toHaveCSS("flex-direction", "column");
  const listActions = popover.locator(".filter-actions").getByText("List actions", { exact: true });
  await expect(listActions).toBeVisible();
  await expect(listActions).toHaveClass("filter-heading");
  await expect(listActions).toHaveCSS("color", await painted(page, "--muted-text"));
  const captions = await listActions.evaluate((el) => {
    const label = el.getBoundingClientRect();
    const commands = [...el.parentElement!.querySelectorAll("button")].map((button) => ({ text: button.textContent, top: button.getBoundingClientRect().top }));
    return { captionTop: label.top, commands, border: getComputedStyle(el).borderTopWidth };
  });
  expect(captions.border).toBe("0px");
  for (const command of captions.commands) expect(captions.captionTop, `List actions sits above ${command.text}`).toBeLessThan(command.top);
  // Focus inside the popover never lights the search field's ring: while a checkbox has it, the field's
  // box-shadow stays none (the global :focus-visible ring used to reach the field through the popover).
  await sleeping.focus();
  await expect(sleeping).toBeFocused();
  expect(await sidebar.locator(".search-field").evaluate((el) => getComputedStyle(el).boxShadow)).toBe("none");

  // Tab walks the shared Show stop, five Hide choices (bot rooms' chats among them) and two commands, then leaves this form.
  const running = popover.getByRole("radio", { name: /^Running/ });
  await running.focus();
  const walked = [];
  for (let i = 0; i < 8; i++) {
    walked.push(await page.evaluate(() => {
      const el = document.activeElement as HTMLInputElement | HTMLButtonElement;
      return el.tagName === "INPUT" ? `${el.type}:${el.getAttribute("aria-describedby") ?? el.name}` : (el.textContent ?? "").trim();
    }));
    await page.keyboard.press("Tab");
  }
  expect(walked).toEqual(["radio:sidebar-quick-filter", "checkbox:filter-hint-sleeping", "checkbox:filter-hint-defaultBranch", "checkbox:filter-hint-automation", "checkbox:filter-hint-agent", "checkbox:filter-hint-bot", "New room", "Refresh sessions"]);
  await running.focus();
  await page.keyboard.press("ArrowDown");
  await expect(popover.getByRole("radio", { name: /^Needs you/ })).toBeChecked();
  await expect(sidebar.getByRole("button", { name: "Clear Needs you filter" })).toBeVisible();
  // The popover covers the token while it is open (the pointer lands on the popover's own rows), so the
  // token is not clicked here: Escape closes the popover and returns the focus to the chip.
  await page.keyboard.press("Escape");
  await expect(popover).toHaveCount(0);
  // The chip's name now says a filter is on, so the exact "Filters" locator no longer matches it.
  await expect(sidebar.locator(".filter-chip")).toBeFocused();
});

test("the Hide heading's Reset shows only while something is hidden, and clears the toggles", async ({ page }) => {
  await signInAndOpen(page, "gamma");
  const sidebar = page.locator(".sidebar");
  await sidebar.getByRole("button", { name: "Filters", exact: true }).click();
  const popover = page.getByRole("dialog", { name: "Filters", exact: true });
  await popover.getByRole("checkbox", { name: /On the default branch/ }).check();
  const reset = popover.getByRole("button", { name: "Reset", exact: true });
  await expect(reset).toBeVisible();
  await expect(reset).toHaveCSS("font-size", "11.5px");
  await expect(reset).toHaveCSS("font-weight", "500");
  await reset.click();
  await expect(reset).toHaveCount(0);
  await expect(popover.getByRole("checkbox", { name: /On the default branch/ })).not.toBeChecked();
  await page.keyboard.press("Escape");
});

test("the harness title is its name and chevron, and its own label", async ({ page }) => {
  await signInAndOpen(page);
  const sidebar = page.locator(".sidebar");
  const trigger = sidebar.locator(".sidebar-head .harness-row");
  // A screen reader hears the harness it switches, not a bare "Harness".
  await expect(trigger).toHaveAttribute("aria-label", /^Harness: .+/);
  const name = (await sidebar.locator(".sidebar-head .harness-row-name").boundingBox())!;
  const chevron = (await sidebar.locator(".sidebar-head .harness-label > svg").boundingBox())!;
  expect(Math.round(chevron.x - (name.x + name.width)), "the chevron hugs the name").toBe(4);
  // The trigger is the words, not the empty half of the row: the hover pill hugs them.
  const field = (await sidebar.locator(".search-field").boundingBox())!;
  const own = (await trigger.boundingBox())!;
  expect(own.width).toBeLessThan(field.width / 2);
  // Its menu's heading is a label in sentence case, like every other heading.
  await trigger.click();
  const head = page.locator(".harness-menu-head");
  await expect(head).toHaveCSS("text-transform", "none");
  await expect(head).toHaveCSS("font-size", "11.5px");
  await expect(head).toHaveCSS("font-weight", "500");
});

test("the hover card follows the row that a finished chat brings under a still pointer", async ({ page, request }) => {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json()) as { id: string };
  const tag = `shuffle ${Date.now().toString(36)}`;
  const say = (id: string, text: string) => request.post(`/api/chats/${id}/messages`, { data: { text, mode: "normal" } });
  const start = async (text: string) => {
    const { chatId } = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
    await say(chatId, text);
    return chatId;
  };
  await signInAndOpen(page);
  await showSidebar(page);
  await page.getByRole("searchbox", { name: "Search sessions" }).fill(tag);
  const rows = page.locator(".sidebar .flat-group .session-item");
  const older = await start(`${tag} older`);
  await expect(rows).toHaveCount(1, { timeout: 20_000 });
  await start(`${tag} newer`);
  await expect(rows).toHaveCount(2, { timeout: 20_000 });
  await expect(rows.first()).toContainText("newer");
  await rows.first().hover();
  const card = page.locator(".session-card");
  await expect(card).toContainText(`${tag} newer`);
  // The older chat answers again and takes the top place. The mouse has not moved, and the card says the row it is on.
  // Its first answer may still be arriving, and a message is refused until that is over.
  await expect.poll(async () => (await say(older, "once more")).ok()).toBe(true);
  await expect(rows.first()).toContainText("older", { timeout: 20_000 });
  await expect(card).toHaveCount(1);
  await expect(card).toContainText(`${tag} older`);
});

test("the list's bottom fade is a scrim under the rows, and the list masks nothing", async ({ page, request }) => {
  const root = process.env.AWUI_E2E_ROOT as string;
  // Its own rows: 14, so the list scrolls and its page leaves a fold — the control that measured 1.35:1
  // inside the fade at the drawer's end.
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json()) as { id: string };
  await Promise.all(
    Array.from({ length: 14 }, async (_, i) => {
      const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
      await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: `fade row ${String(i + 1).padStart(2, "0")}`, mode: "normal" } });
    }),
  );
  await page.setViewportSize({ width: 1280, height: 520 });
  await signInAndOpen(page);
  await showSidebar(page);
  await page.getByRole("searchbox", { name: "Search sessions" }).fill("fade row");
  const sidebar = page.locator(".sidebar");
  const list = sidebar.locator(".session-list");
  await expect(sidebar.locator(".flat-group .session-item")).toHaveCount(12, { timeout: 20_000 });

  // The scroller is not a masked stacking context any more. A mask on it clipped every fixed popup drawn
  // inside it: the row menu's foot faded into the footer, and the hover card beside the rail disappeared
  // whole, leaving its shadow as a band on the list's edge. Playwright's visibility ignores masks, which is
  // how both shipped.
  await expect(list).toHaveCSS("mask-image", "none");
  await expect(list).toHaveCSS("-webkit-mask-image", "none");

  // The fade is the list's last child: a sticky scrim, as tall as the footer tray, with the scroller's own
  // tail set to it, so the fade covers the tail at the end and never a row.
  const fade = await page.evaluate(() => {
    const list = document.querySelector<HTMLElement>(".sidebar .session-list");
    const tray = list?.querySelector<HTMLElement>(".list-tray");
    if (!list || !tray) return null;
    const style = getComputedStyle(tray);
    return { position: style.position, bottom: style.bottom, height: style.height, gradient: style.backgroundImage, last: list.lastElementChild === tray, tail: getComputedStyle(list).paddingBottom };
  });
  expect(fade, "the list ends in its tray").not.toBeNull();
  const tray = fade as { position: string; bottom: string; height: string; gradient: string; last: boolean; tail: string };
  expect(tray.position, "a sticky scrim, not a mask").toBe("sticky");
  expect(tray.bottom).toBe("0px");
  expect(tray.last, "the tray is the list's last child, so it paints over the rows").toBe(true);
  // The fade reaches ink over one full 16px subline. A 10px ramp showed a whole half-line at full ink and
  // then cut it through the x-height. The title above that one 18px line box stays crisp.
  expect(tray.gradient).toContain("gradient");
  expect(tray.gradient, "the fade starts 16px above the tray's bottom edge").toContain("calc(100% - 16px)");
  expect(tray.height, "the fade is the footer tray's own height").toBe(await sidebar.locator(".sidebar-footer").evaluate((el) => getComputedStyle(el).height));
  expect(tray.tail, "the scroller has no tail of its own: the tray is it").toBe("0px");

  // And the row a pointer is on is never behind the fade: it comes up one layer, over the sticky scrims (the
  // tray and the top fade are z-index 2), so the words it lights stay at full ink.
  const firstRow = sidebar.locator(".flat-group .session-item").first();
  await firstRow.hover();
  const layers = await page.evaluate(() => {
    const list = document.querySelector<HTMLElement>(".sidebar .session-list");
    const row = list?.querySelector<HTMLElement>(".session-item:hover");
    const scrim = list?.querySelector<HTMLElement>(".list-tray");
    return row && scrim ? { row: getComputedStyle(row).zIndex, tray: getComputedStyle(scrim).zIndex } : null;
  });
  expect(layers, "a hovered row and the tray").not.toBeNull();
  expect(Number((layers as { row: string }).row), "the row under the pointer is above the tray").toBeGreaterThan(Number((layers as { tray: string }).tray));

  // The hover card opens beside the rail, past the list's right edge: the popup a mask on the scroller ate.
  const first = sidebar.locator(".flat-group .session-item").first();
  await first.hover();
  await expect(page.locator(".session-card")).toBeVisible();
  const card = await page.evaluate(() => {
    const card = document.querySelector(".session-card")?.getBoundingClientRect();
    const list = document.querySelector(".sidebar .session-list")?.getBoundingClientRect();
    return card && list ? { cardRight: card.right, listRight: list.right } : null;
  });
  expect(card, "the hover card drew").not.toBeNull();
  expect((card as { cardRight: number }).cardRight, "the card reaches past the list").toBeGreaterThan((card as { listRight: number }).listRight + 40);

  // At rest the tray sits on the scroller's real bottom edge (a tail of its own height pushed it 36px up
  // and greyed a row in the middle of the list), and a search's first result is not displaced under its
  // heading (a negative top margin made the heading read as stuck, with a fade over that result).
  const atRest = await page.evaluate(() => {
    const list = document.querySelector<HTMLElement>(".sidebar .session-list");
    if (!list) return null;
    list.scrollTop = 0;
    const tray = list.querySelector(".list-tray")?.getBoundingClientRect();
    const box = list.getBoundingClientRect();
    const head = list.querySelector(".date-divider")?.getBoundingClientRect();
    const first = list.querySelector(".session-item")?.getBoundingClientRect();
    return { trayGap: tray ? Math.abs(tray.bottom - box.bottom) : null, firstBelowHead: head && first ? first.top - head.bottom : null };
  });
  expect(atRest?.trayGap ?? 99, "the tray is on the list's real bottom edge").toBeLessThanOrEqual(0.5);
  expect(atRest?.firstBelowHead ?? -99, "the first result sits under its heading").toBeGreaterThanOrEqual(-0.5);

  // At the end of the list nothing sits inside the fade: the last row and the fold under it rest above it,
  // where before the tail was 12px and the fade 36, so the fold was drawn through it.
  const rest = await page.evaluate(() => {
    const list = document.querySelector<HTMLElement>(".sidebar .session-list");
    if (!list) return null;
    list.scrollTop = list.scrollHeight;
    const trayTop = list.querySelector(".list-tray")?.getBoundingClientRect().top ?? null;
    const items = [...list.querySelectorAll<HTMLElement>(".session-item, .show-more")];
    const bottom = items[items.length - 1]?.getBoundingClientRect().bottom ?? null;
    return { trayTop, bottom, scrolls: list.scrollHeight > list.clientHeight + 40 };
  });
  expect(rest?.scrolls, "the list has more rows than its height").toBe(true);
  expect(rest?.bottom ?? 99, "the end of the list rests above the fade").toBeLessThanOrEqual((rest?.trayTop ?? 0) + 0.5);

  // A menu from the last row runs to the window's own edge: its foot is a real item under the pointer, not
  // a faded band (S04 lost "Archive" in the tray).
  const last = sidebar.locator(".flat-group .session-item").last();
  await last.hover();
  await last.getByRole("button", { name: /^More for / }).click();
  const menu = page.locator(".row-menu");
  await expect(menu).toBeVisible();
  // Its unfurl scales it for a moment, and a box read mid-animation is smaller than the one it paints.
  await expect.poll(async () => menu.evaluate((el) => el.getAnimations().length)).toBe(0);
  // The menu's own bottom edge is its content, not another layer's: a menu taller than the room under its
  // row scrolls, and the pointer there finds the menu.
  const foot = await page.evaluate(() => {
    const menu = document.querySelector<HTMLElement>(".row-menu");
    const box = menu?.getBoundingClientRect();
    if (!menu || !box) return null;
    const hit = document.elementFromPoint(box.left + box.width / 2, box.bottom - 4);
    return { inside: Boolean(hit?.closest(".row-menu")), hit: hit ? `${hit.tagName}.${String(hit.className)}` : null };
  });
  expect(foot, "the menu drew").not.toBeNull();
  expect(foot?.inside, `the menu's last row is a real target (found ${foot?.hit})`).toBe(true);
});


test.describe("phone drawer", () => {
  test.use({ hasTouch: true, isMobile: true });
  test("an actual hover owns More instead of the age on a touch-capable device", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "a row with a long two-line fact for hover ownership");
    await newChat(page);
    await sendAndWait(page, "make the first chat nonactive");
    await page.getByRole("button", { name: "Open menu", exact: true }).click();
    const item = page.locator(".sidebar .session-item", { hasText: "hover ownership" }).first();
    // The ⋯ takes the words, not the row's state mark: a row with no leading column keeps its ring or amber dot here.
    const meta = item.locator(".session-meta > .session-time");
    const more = item.locator(".session-more");
    await expect.poll(async () => page.evaluate(() => matchMedia("(pointer: coarse)").matches), "the test has a coarse pointer area").toBe(true);
    await item.hover();
    await expect.poll(async () => meta.evaluate((el) => getComputedStyle(el).opacity === "0" || getComputedStyle(el).visibility === "hidden"), "hover hides the age instead of painting More over it").toBe(true);
    await expect(more).toHaveCSS("opacity", "1");
    await expect(more).toHaveCSS("pointer-events", "auto");
  });

  test("the phone drawer has a bottom New chat and 44px filter/search targets", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await signInAndOpen(page);
    await page.getByRole("button", { name: "Open menu" }).click();
    const drawer = page.locator(".sidebar");
    await expect(drawer.getByRole("button", { name: "Close menu" })).toBeVisible();
    const newChat = drawer.getByRole("button", { name: "New chat" });
    await expect(newChat).toBeVisible();
    await expect(newChat).toHaveCSS("height", "44px");
    const action = await newChat.boundingBox();
    const footer = await drawer.locator(".sidebar-footer").boundingBox();
    expect(action!.y + action!.height).toBeLessThanOrEqual(footer!.y);
    await expect(drawer.locator(".search-field")).toHaveCSS("height", "44px");
    expect((await drawer.getByRole("button", { name: "Filters", exact: true }).boundingBox())!.height).toBe(44);
    // The filter is a glyph flush in the field's end, not a bordered 44 px square beside it: the field is the
    // box, the chip is the target. Polled, since the drawer slides in for 160 ms.
    const filter = drawer.getByRole("button", { name: "Filters", exact: true });
    await expect(drawer.getByRole("button", { name: "Sidebar view: Recent", exact: true })).toBeVisible();
    await expect(drawer.locator(".view-switch")).toHaveCSS("height", "44px");
    await filter.click();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("radiogroup", { name: "View", exact: true })).toBeHidden();
    await expect(page.getByRole("dialog", { name: "Filters", exact: true })).toHaveCount(0);
    await expect(drawer).toHaveClass(/is-open/);
    await expect(newChat).toBeVisible();
    await expect(newChat).toHaveCSS("border-radius", "10px");
    await page.setViewportSize({ width: 375, height: 844 });
    await expect(drawer.locator(".sidebar-view-control")).toBeVisible();
    expect((await drawer.getByRole("searchbox", { name: "Search sessions" }).boundingBox())!.width).toBeGreaterThanOrEqual(149.5);
    await expect(drawer.locator(".view-switch")).toHaveCSS("height", "44px");
    await page.setViewportSize({ width: 360, height: 844 });
    await expect(drawer.locator(".sidebar-view-control")).toBeHidden();
    await filter.click();
    await expect(page.getByRole("radiogroup", { name: "View", exact: true })).toBeVisible();
    await page.keyboard.press("Escape");
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(filter).toHaveCSS("position", "absolute");
    await expect(drawer.getByRole("searchbox", { name: "Search sessions" })).toHaveCSS("min-width", "150px");
    await expect(filter).toHaveCSS("border-top-width", "0px");
    await expect
      .poll(async () => {
        const field = (await drawer.locator(".search-field").boundingBox())!;
        const chip = (await filter.boundingBox())!;
        return {
          end: Math.round(chip.x + chip.width - (field.x + field.width - 4)),
          fill: Math.round(chip.height - field.height),
          top: Math.round(chip.y - field.y),
        };
      })
      .toEqual({ end: 0, fill: 0, top: 0 });
    // The head is a 44 px touch row: the close fills it in place of the 40 px icon buttons, and the sticky New chat
    // pill is the only way to start one, since the head's compose button is gone.
    const head = (await drawer.locator(".sidebar-head").boundingBox())!;
    expect(Math.round(head.height)).toBe(44);
    const close = (await drawer.getByRole("button", { name: "Close menu" }).boundingBox())!;
    expect([Math.round(close.width), Math.round(close.height)]).toEqual([44, 44]);
    expect(Math.round((await drawer.getByRole("button", { name: "Close menu" }).locator("svg").boundingBox())!.width), "the ✕ stays 16 px").toBe(16);
    await expect(drawer.getByRole("button", { name: "New chat", exact: true })).toBeHidden();
    // The glyph-sized footer controls take the thumb's 44 inside the tray that already stands 44 high; both icon
    // buttons are checked, so one of them cannot hide behind the other's pass.
    const footerButtons = await drawer.locator(".sidebar-footer .icon-btn").all();
    expect(footerButtons.length).toBe(2);
    for (const button of footerButtons) {
      const box = (await button.boundingBox())!;
      expect([Math.round(box.width), Math.round(box.height)]).toEqual([44, 44]);
      // The target grew to the thumb's 44; the glyph it draws did not.
      expect(Math.round((await button.locator("svg").boundingBox())!.width)).toBe(16);
    }
    const tray = (await drawer.locator(".sidebar-footer").boundingBox())!;
    expect(Math.round(tray.height), "the tray itself does not grow").toBe(44);
    await expect(drawer.locator(".sidebar-footer .usage-link")).toHaveCSS("height", "44px");
    await expect(drawer.locator(".sidebar-head .harness-row")).toHaveCSS("min-height", "44px");
    // The chat header's hamburger is the way back in, and it carries the same 44 px target.
    const opener = page.getByRole("button", { name: "Open menu" });
    expect(await opener.evaluate((el) => [getComputedStyle(el).width, getComputedStyle(el).height])).toEqual(["44px", "44px"]);
    // The pill takes the medium radius, as every other control of its size does.
    const radius = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--r-md").trim());
    expect(radius).toBe("10px");
    await expect(newChat).toHaveCSS("border-radius", radius);
    await expect(newChat).toBeVisible();
  });

  test("a row's menu stays inside a 390 and a 360 px viewport", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "a row for the phone menu clamp");
    for (const width of [390, 360]) {
      await page.setViewportSize({ width, height: 844 });
      await showSidebar(page);
      const row = page.locator(".sidebar .session").first();
      await expect(row).toBeVisible();
      // A phone has no hover: the long press's context menu is the row menu's own gesture.
      await row.evaluate((el) => {
        const box = el.getBoundingClientRect();
        el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: box.right - 30, clientY: box.top + 20 }));
      });
      const menu = page.locator(".sidebar .row-menu");
      await expect(menu).toBeVisible();
      const box = (await menu.boundingBox())!;
      expect(box.x, "the menu starts inside the left edge").toBeGreaterThanOrEqual(8);
      expect(Math.round(box.x + box.width), "and ends inside the right one").toBeLessThanOrEqual(width - 8);
      await page.keyboard.press("Escape");
      await expect(menu).toHaveCount(0);
    }
  });

  isolatedTest("a real phone scroll starts a row or heading below the 24px scrim", async ({ page, request }) => {
    test.setTimeout(60_000);
    const root = process.env.AWUI_E2E_ROOT as string;
    const other = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/beta` } })).json()) as { id: string };
    const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: other.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: "a second project for the phone snap", mode: "normal" } });
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
    // Keep the required viewport while giving this small fixture a short scrollport. The CSS route changes
    // only drawer geometry; the scroll itself is real CDP touch events, never a scrollTop assignment.
    await page.route("**/assets/*.css", async (route) => {
      const response = await route.fetch();
      await route.fulfill({ response, body: `${await response.text()}\n.sidebar .session-list { min-height: 0; height: 180px; flex: none; }` });
    });
    await expect.poll(() => page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(true);
    await signInAndOpen(page);
    for (let n = 1; n <= 6; n++) {
      await newChat(page);
      await sendAndWait(page, `real phone snap row ${n}`);
    }
    await showSidebar(page);
    const list = page.locator(".sidebar .session-list");
    expect(await list.locator(".session-item").count()).toBeGreaterThanOrEqual(6);
    expect(await list.evaluate((element) => element.scrollHeight > element.clientHeight + 24), "the list really overflows").toBe(true);
    const box = (await list.boundingBox())!;
    const x = Math.round(box.x + box.width / 2);
    const startY = Math.round(box.y + box.height * 0.7);
    await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y: startY }] });
    for (let step = 1; step <= 8; step++) {
      await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: startY - step * 8 }] });
      await page.waitForTimeout(16);
    }
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await expect.poll(() => list.evaluate((element) => element.scrollTop)).toBeGreaterThan(0);
    await expect(list.locator(".list-scrim")).toBeVisible();
    await expect(list).toHaveCSS("scroll-snap-type", "y");
    const readSnap = () => list.evaluate((element) => {
      const box = element.getBoundingClientRect();
      const full = [...element.querySelectorAll<HTMLElement>(".session-item, .project-head, .date-divider")].find((row) => row.getBoundingClientRect().top >= box.top - 1 && row.getBoundingClientRect().bottom <= box.bottom + 1);
      return {
        inset: full ? full.getBoundingClientRect().top - box.top : -999,
        text: full?.textContent ?? "",
        heading: full?.classList.contains("project-head") || full?.classList.contains("date-divider") || false,
        hasTitle: Boolean(full?.querySelector(".session-title")),
        padding: getComputedStyle(element).scrollPaddingTop,
        dateSnap: getComputedStyle(element.querySelector(".date-divider")!).scrollSnapAlign,
      };
    });
    await expect.poll(async () => (await readSnap()).inset, {
      message: "the first fully visible row or heading clears the scrim's bottom",
    }).toBeGreaterThanOrEqual(24 - 1);
    const snapped = await readSnap();
    expect(snapped.heading || snapped.hasTitle, `a title-less subline does not start the viewport: ${snapped.text}`).toBe(true);
    expect(snapped.padding).toBe("24px");
    expect(snapped.dateSnap).toBe("start");
    await useProjectsView(page);
    await page.reload();
    await showSidebar(page);
    await showAllProjects(page);
    await expect(list.locator(".date-divider")).toHaveCount(0);
    await expect(list.locator(".project-head").first()).toHaveCSS("scroll-snap-align", "start");
    await expect(list.locator(".project-head").first()).toBeVisible();
    const grouped = (await list.boundingBox())!;
    const gx = Math.round(grouped.x + grouped.width / 2);
    const gy = Math.round(grouped.y + grouped.height * 0.7);
    await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: gx, y: gy }] });
    for (let step = 1; step <= 8; step++) {
      await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: gx, y: gy - step * 8 }] });
      await page.waitForTimeout(16);
    }
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await expect.poll(() => list.evaluate((element) => element.scrollTop)).toBeGreaterThan(0);
    await expect.poll(async () => list.evaluate((element) => {
      const top = element.getBoundingClientRect().top;
      const first = [...element.querySelectorAll<HTMLElement>(".session-item, .project-head")].find((row) => row.getBoundingClientRect().top >= top - 1 && row.getBoundingClientRect().bottom <= element.getBoundingClientRect().bottom + 1);
      return first ? first.getBoundingClientRect().top - top : 0;
    })).toBeGreaterThanOrEqual(19);
  });
  test("the drawer's list fades under the head only once it has scrolled", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 520 });
    await signInAndOpen(page);
    // A short window, and rows enough to scroll past it: the fade is for a list that runs under the head.
    for (const n of [1, 2, 3, 4]) {
      await newChat(page);
      await sendAndWait(page, `a row for the drawer fade ${n}`);
    }
    await showSidebar(page);
    const list = page.locator(".sidebar .session-list");
    expect(await list.evaluate((el) => el.scrollHeight > el.clientHeight + 24), "the seeded rows overflow").toBe(true);
    await expect(list.locator(".list-scrim")).toHaveCount(0);
    await list.evaluate((el) => { el.scrollTop = 120; });
    const scrim = list.locator(".list-scrim");
    await expect(scrim).toBeVisible();
    expect((await scrim.boundingBox())!.height, "a 24 px fade: a phone row is taller than the desktop's").toBe(24);
    // A real scroll engages row snapping: the settled row starts below the 24px fade, not under it.
    await expect(list).toHaveCSS("scroll-snap-type", "y");
    await expect(list).toHaveCSS("scroll-padding-top", "24px");
    await expect(list.locator(".session-item").first()).toHaveCSS("scroll-snap-align", "start");
    await expect.poll(() => list.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
    await list.evaluate((el) => { el.scrollTop = 0; });
    await expect(list.locator(".list-scrim")).toHaveCount(0);
  });

test("a desktop list wears a top scrim while it is scrolled", async ({ page }) => {
  await page.setViewportSize({ width: 1360, height: 520 });
  await signInAndOpen(page);
  for (const n of [1, 2, 3, 4, 5, 6, 7, 8]) {
    await newChat(page);
    await sendAndWait(page, `a row for the desktop fade ${n}`);
  }
  await showSidebar(page);
  const list = page.locator(".sidebar .session-list");
  expect(await list.evaluate((el) => el.scrollHeight > el.clientHeight + 24), "the rows overflow").toBe(true);
  await expect(list.locator(".list-scrim")).toHaveCount(0);
  await list.evaluate((el) => { el.scrollTop = 600; });
  await expect(list.locator(".list-scrim")).toBeVisible();
  await list.evaluate((el) => { el.scrollTop = 0; });
  await expect(list.locator(".list-scrim")).toHaveCount(0);
});
  test("date headings are plain dividers, and the list's top fade is the only edge a scrolled row meets", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 520 });
    await signInAndOpen(page);
    for (const n of [1, 2, 3, 4]) {
      await newChat(page);
      await sendAndWait(page, `a row for the plain heading ${n}`);
    }
    await showSidebar(page);
    const list = page.locator(".sidebar .session-list");
    await expect(list.locator(".date-divider").first()).toBeVisible();
    await list.evaluate((el) => { el.scrollTop = 600; });
    // A sticky heading cut a passing row in half and left its subline crisp below; nothing in the list sticks
    // but the two scrims.
    const sticky = await list.evaluate((el) => [...el.querySelectorAll<HTMLElement>("*")].filter((n) => getComputedStyle(n).position === "sticky").map((n) => n.className));
    expect(sticky.filter((c) => c.includes("date-divider") || c.includes("section")), "no heading sticks").toEqual([]);
    expect(await list.locator(".date-divider").first().evaluate((el) => getComputedStyle(el).position)).toBe("static");
  });

  test("Escape closes the drawer while an open Working section is in it", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 700 });
    await signInAndOpen(page);
    await newChat(page);
    await send(page, "slow keep a run going for the drawer " + "word ".repeat(1200));
    await newChat(page);
    await sendAndWait(page, "another chat on screen");
    await showSidebar(page);
    // An open section head is aria-expanded too, and used to stop Escape from reaching the drawer.
    await expect(page.locator('.sidebar [data-testid="working-group"] .project-toggle[aria-expanded="true"]')).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.locator(".sidebar")).not.toBeInViewport();
  });

  test("a scrolled phone drawer keeps a waiting chat one tap away", async ({ page, request }) => {
  await page.setViewportSize({ width: 390, height: 520 });
  // This case owns its project, so unrelated pending approvals cannot be counted by its intended shortcut.
  await useProjectsView(page);
  const ownedProject = path.join(process.env.AWUI_E2E_ROOT as string, "phone-shortcut");
  mkdirSync(ownedProject, { recursive: true });
  await signInAndOpen(page, "phone-shortcut");
  await newChat(page);
  await send(page, "please ask first for the phone shortcut");
  await expect(page.getByTestId("approval-card")).toBeVisible();
    // The rest of the history comes from the API: a tab per filler would stack a tab strip over the list and
    // test the drawer's tab section instead of the end of the list.
    const sessions = (await (await request.get("/api/sessions")).json()) as { sessions: { title: string; workspaceId: string }[] };
    const workspaceId = sessions.sessions.find((s) => s.title.includes("please ask first for the phone shortcut"))!.workspaceId;
    for (let n = 1; n <= 13; n++) {
      const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId } })).json()) as { chatId: string };
      await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: `phone attention filler ${n}`, mode: "normal" } });
    }
    await showSidebar(page);
    // A running chat sits in Working, not in the flat list: wait for the API's runs to settle.
    await expect(page.locator('.sidebar [data-testid="working-group"]')).toHaveCount(0, { timeout: 30_000 });
    const ownedRows = page.locator(".sidebar .session-item").filter({ hasText: "phone attention filler 13" }).first();
    for (let n = 0; n < 3 && !(await ownedRows.count()); n++) {
      await page.locator(".sidebar .session-list .show-more").click();
    }
    await expect(ownedRows).toBeVisible({ timeout: 15_000 });
    await ownedRows.click();
    await showSidebar(page);
    const list = page.locator(".sidebar .session-list");
    await list.evaluate((el) => { el.scrollTop = 0; });
    const shortcut = page.locator(".sidebar .needs-you-shortcut");
    await expect(shortcut).toBeHidden();
    // No tail while the pill is away: the reserve belongs to the floating pill, not to every list.
    await expect(list).toHaveCSS("padding-bottom", "0px");
    await list.evaluate((el) => { el.scrollTop = el.scrollHeight; });
    await expect(shortcut).toBeVisible();
    // The pill's tail appears with it, so the end moves: scroll again and check the real end,
    // where Show more and the last row rest as close to the pill as they ever can.
    await list.evaluate((el) => { el.scrollTop = el.scrollHeight; });
    await expect.poll(() => list.evaluate((el) => el.scrollTop + el.clientHeight >= el.scrollHeight - 1)).toBe(true);
    await expect(shortcut).toHaveCSS("height", "44px");
    await expect(shortcut).toHaveCSS("border-radius", "999px");
    const pill = await page.locator(".sidebar .drawer-new-chat").boundingBox();
    const above = await shortcut.boundingBox();
    expect(above!.y + above!.height).toBeLessThanOrEqual(pill!.y + 0.5);
    await expect(shortcut).toHaveText("1 needs you");
    const shortcutStyle = await shortcut.evaluate((el) => ({ right: getComputedStyle(el).right, shadow: getComputedStyle(el).boxShadow }));
    expect(shortcutStyle.right).toBe("10px");
    expect(shortcutStyle.shadow).not.toBe("none");
    expect(Number.parseFloat(await list.evaluate((el) => getComputedStyle(el).scrollPaddingBottom))).toBeGreaterThanOrEqual(120);
    await expect(list).toHaveCSS("padding-bottom", "44px");
    // The pill is up, so the list keeps one touch row of tail and the last row and Show more rest above the
    // pill's band.
    const more = list.locator(".show-more").first();
    await expect(more).toBeVisible();
    await expect(more).toContainText("Show");
    const moreBox = (await more.boundingBox())!;
    expect(moreBox.y + moreBox.height, "the Show-more row ends above the pill's top").toBeLessThanOrEqual(above!.y + 1);
    // A box is not a target. Ask the page what sits at the Show-more row's right end and at the last row's, at
    // the real end of the list: a floating pill over either one fails here instead of swallowing the tap.
    const hits = await page.evaluate(() => {
      const listEl = document.querySelector<HTMLElement>(".sidebar .session-list")!;
      const rows = [...listEl.querySelectorAll<HTMLElement>(".session-item")].filter((el) => el.getBoundingClientRect().height > 0);
      const targets = { more: listEl.querySelector<HTMLElement>(".show-more")!, row: rows[rows.length - 1]! };
      const hit = (el: HTMLElement) => {
        const b = el.getBoundingClientRect();
        const x = Math.round(b.right - 4);
        const y = Math.round(b.top + b.height / 2);
        const at = document.elementFromPoint(x, y);
        return { x, y, at: at ? `${at.tagName.toLowerCase()}.${String(at.className)}` : null, more: Boolean(at?.closest(".show-more")), row: Boolean(at?.closest(".session-item")) };
      };
      return { more: hit(targets.more), row: hit(targets.row) };
    });
    expect(hits.more.more, `Show more owns (${hits.more.x},${hits.more.y}); the page found ${hits.more.at}`).toBe(true);
    expect(hits.row.row, `the last row owns (${hits.row.x},${hits.row.y}); the page found ${hits.row.at}`).toBe(true);
    // The real history expands in place: the row that now ends the list must be its own target too, not only the
    // page that was there before the tap. The server is shared, so one tap may not exhaust a longer fold; the
    // taps after the first are setup, and the first one is the hit-tested click.
    await more.click();
    for (let n = 0; n < 5 && (await page.locator(".sidebar .session-list .show-more").count()) > 0; n++) {
      await page.evaluate(() => document.querySelector<HTMLElement>(".sidebar .session-list .show-more")?.click());
      await page.waitForTimeout(80);
    }
    await expect(more).toHaveCount(0);
    await list.evaluate((el) => { el.scrollTop = el.scrollHeight; });
    await list.evaluate((el) => { el.scrollTop = el.scrollHeight; });
    await expect.poll(() => list.evaluate((el) => el.scrollTop + el.clientHeight >= el.scrollHeight - 1)).toBe(true);
    const expanded = await page.evaluate(() => {
      const listEl = document.querySelector<HTMLElement>(".sidebar .session-list")!;
      const rows = [...listEl.querySelectorAll<HTMLElement>(".session-item")].filter((el) => el.getBoundingClientRect().height > 0);
      const last = rows[rows.length - 1]!;
      const b = last.getBoundingClientRect();
      const x = Math.round(b.right - 4);
      const y = Math.round(b.top + b.height / 2);
      const at = document.elementFromPoint(x, y);
      return { x, y, at: at ? `${at.tagName.toLowerCase()}.${String(at.className)}` : null, row: Boolean(at?.closest(".session-item")) };
    });
    expect(expanded.row, `the expanded end's last row owns (${expanded.x},${expanded.y}); the page found ${expanded.at}`).toBe(true);
    await shortcut.click();
    await expect(page.getByTestId("approval-card")).toBeVisible();
  });
});

test("the needs-you shortcut is the phone drawer's: a desktop list never draws it", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "please ask first for the desktop shortcut");
  await expect(page.getByTestId("approval-card")).toBeVisible();
  // The chat on screen stays out of Needs you, so look at the list from another chat.
  await newChat(page);
  await sendAndWait(page, "another chat on screen");
  await showSidebar(page);
  await expect(page.locator('.sidebar [data-testid="needs-group"]')).toBeVisible();
  await expect(page.locator(".sidebar .needs-you-shortcut")).toBeHidden();
});

test("the row whose ⋯ menu is open keeps a wash, so the menu names its row", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "menu owner row");
  // A second chat on screen, so the row under test is an ordinary one (the open session has a wash of its
  // own, drawn behind the list).
  await newChat(page);
  await sendAndWait(page, "the chat on screen");
  await showSidebar(page);
  const item = page.getByRole("complementary", { name: "Sessions" }).locator(".session-item", { hasText: "menu owner row" }).first();
  const session = item.locator(".session");
  // At rest the row is the panel's own surface, with no wash of its own.
  await expect(session).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  // Opened from the keyboard, so the pointer is nowhere near the row: what lights it is the open menu.
  await session.press("Shift+F10");
  await expect(page.getByRole("menu")).toBeVisible();
  // Its 90ms fade runs; once it has finished, the row sits on the same wash the pointer gives it.
  await expect.poll(async () => session.evaluate((el) => el.getAnimations().length)).toBe(0);
  const open = await session.evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(open, "the menu's own row stays lit while it is open").not.toBe("rgba(0, 0, 0, 0)");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  // Hovered on every look: another chat settling can move the row out from under a still pointer.
  await expect.poll(async () => {
    await session.hover();
    return session.evaluate((el) => getComputedStyle(el).backgroundColor);
  }).toBe(open);
});

test("the open row's wash takes one step less on a light page", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "the open row");
  await showSidebar(page);
  // The wash is drawn behind the list (`.session-active-bg`), so the row keeps its own transparent box.
  // Other lists (a folded section) can hold a wash of their own that is not drawn: take the visible one.
  const wash = page.locator(".session-active-bg:visible").first();
  await expect(wash).toBeVisible();
  const dark = await wash.evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(dark, "the open row sits on a wash, not on the panel").not.toBe("rgba(0, 0, 0, 0)");
  // The same hue, one step quieter: 8% of the harness colour instead of 12%.
  await page.evaluate(() => {
    document.documentElement.dataset.theme = "light";
  });
  await expect.poll(async () => wash.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toBe(dark);
  // The rule is what carries the state either way, so it stays in both schemes: a free-standing 3 x 18 pill inside the row's padding,
  // never a sliver cut by the row's radius.
  const rule = await wash.evaluate((el) => {
    const style = getComputedStyle(el, "::before");
    return { content: style.content, width: style.width, height: style.height, left: style.left, radius: style.borderTopLeftRadius };
  });
  expect(rule).toEqual({ content: '""', width: "3px", height: "18px", left: "3px", radius: "2px" });
});

test("the open row's second rank clears 4.5:1 on its own wash, in both schemes", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "the open row's second rank");
  await showSidebar(page);
  // The row's supporting words (its subline's project, or the age) sit on the harness wash, where the
  // panel's muted ink falls short: the old 88/12 mix measured 4.16:1 on the owner's dark theme (#a2a5b1 on
  // #3b4057) while the CSS claimed 5.2. 72/28 is the mix now, and the two shipped schemes are held to AA
  // here. This suite's server serves a fixture theme whose muted ink sits exactly at 4.5:1 on its own
  // surfaces, so the served scheme comes off the page first (its stylesheet, and the properties the app
  // wrote on :root) and what is measured is tokens.css's own two palettes, which is what a device picks.
  await page.evaluate(() => {
    document.getElementById("theme-boot")?.remove();
    const root = document.documentElement;
    for (const name of [...root.style]) if (name.startsWith("--")) root.style.removeProperty(name);
  });
  for (const scheme of ["dark", "light"] as const) {
    await page.evaluate((theme) => {
      document.documentElement.dataset.theme = theme;
    }, scheme);
    const pair = await page.evaluate(() => {
      const row = document.querySelector(".sidebar .session.is-active");
      const wash = document.querySelector(".session-active-bg:not([hidden])");
      const words = row?.querySelector(".session-sub, .session-meta");
      return row && wash && words ? { ink: getComputedStyle(words).color, wash: getComputedStyle(wash).backgroundColor } : null;
    });
    expect(pair, `the open row's words and its wash (${scheme})`).not.toBeNull();
    const seen = pair as { ink: string; wash: string };
    expect(await contrastOf(page, seen.ink, seen.wash), `the second rank on the wash, ${scheme}`).toBeGreaterThanOrEqual(4.5);
  }

  // The case the mix was chosen for: the owner's own dark theme, whose wash is #3b4057 and whose muted ink
  // #9ca0b0 — the pair that measured 4.16:1 at 88/12. Painted onto the sidebar, so the words and the wash are
  // read from the page exactly as they were then.
  const owned = await page.evaluate(() => {
    const sidebar = document.querySelector(".sidebar") as HTMLElement;
    sidebar.style.setProperty("--sidebar-active-wash", "#3b4057");
    sidebar.style.setProperty("--muted-text", "#9ca0b0");
    sidebar.style.setProperty("--text", "#cdd6f4");
    const row = document.querySelector(".sidebar .session.is-active");
    const wash = document.querySelector(".session-active-bg:not([hidden])");
    const words = row?.querySelector(".session-sub, .session-meta");
    return row && wash && words ? { ink: getComputedStyle(words).color, wash: getComputedStyle(wash).backgroundColor } : null;
  });
  expect(owned, "the open row's words and the owner's wash").not.toBeNull();
  const painted = owned as { ink: string; wash: string };
  expect(await contrastOf(page, painted.ink, painted.wash), "the second rank on the owner's wash").toBeGreaterThanOrEqual(4.5);
});

test("the harness menu is exactly as wide as the search field and starts on the same edge", async ({ page }) => {
  await signInAndOpen(page);
  await showSidebar(page);
  const sidebar = page.locator(".sidebar");
  await sidebar.getByRole("button", { name: /^Harness: / }).click();
  const menu = page.getByRole("listbox", { name: "Harness" });
  await expect(menu).toBeVisible();
  await expect.poll(async () => menu.evaluate((el) => el.getAnimations().length)).toBe(0);
  const m = (await menu.boundingBox())!;
  const f = (await sidebar.locator(".search-field").boundingBox())!;
  expect(Math.abs(m.x - f.x), "the menu starts on the field's left edge").toBeLessThanOrEqual(8.5);
  expect(Math.abs(m.x + m.width - (f.x + f.width)), "and ends on its right edge").toBeLessThanOrEqual(8.5);
});

test("a run's mark holds still and swells on the one working clock", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow working mark");
  await expect(page.locator(".status.status-running")).toBeVisible();
  // A harness-led row with a subline draws the run on its avatar tile's ring (::after); any other row draws the 10px working ring.
  const tile = page.locator(".session.has-avatar.is-working > .session-harness").first();
  const onTile = (await tile.count()) > 0;
  const ring = onTile ? tile : page.locator(".session .working-ring").first();
  await expect(ring).toBeVisible();
  const marks = await page.evaluate((onTile) => {
    const pulse = getComputedStyle(document.documentElement).getPropertyValue("--dur-pulse").trim();
    const ring = onTile ? document.querySelector(".session.has-avatar.is-working > .session-harness") : document.querySelector(".session .working-ring");
    const pseudo = onTile ? "::after" : undefined;
    const dot = document.querySelector(".status.status-running");
    const stop = document.querySelector(".round-btn.is-stop");
    const read = (el: Element | null, part?: string) => (el ? { name: getComputedStyle(el, el.classList.contains("is-stop") ? "::before" : part).animationName, duration: getComputedStyle(el, el.classList.contains("is-stop") ? "::before" : part).animationDuration } : null);
    const readDot = dot ? { name: getComputedStyle(dot, "::before").animationName, duration: getComputedStyle(dot, "::before").animationDuration } : null;
    return { pulse, ring: read(ring, pseudo), dot: readDot, stop: read(stop) };
  }, onTile);
  expect(marks.ring, "the sidebar row has a working ring").not.toBeNull();
  // One language: a still mark swelling on the app's working clock, never a spinner beside it.
  expect(marks.ring!.name).toBe("working-pulse");
  expect(marks.ring!.duration).toBe(marks.pulse);
  // The whole ring pulses: a bright quarter over a faint track only said "moving" while the quarter moved, and this
  // swell never turns it, so a still arc read as the letter C.
  const drawn = await ring.evaluate((el, onTile) => {
    const style = getComputedStyle(el, onTile ? "::after" : undefined);
    return [style.borderTopColor, style.borderRightColor, style.borderBottomColor, style.borderLeftColor];
  }, onTile);
  expect(new Set(drawn).size, "every side of the ring takes the same ink").toBe(1);
  expect(drawn[0], "and that ink is the mark's own colour").not.toBe("rgba(0, 0, 0, 0)");
  expect(marks.dot, "the header's running dot").not.toBeNull();
  expect(marks.dot!.name, "the header's running dot takes the same clock").toBe("working-pulse");
  expect(marks.dot!.duration).toBe(marks.pulse);
  expect(marks.stop, "and the composer's stop arc orbits its rim").not.toBeNull();
  expect(marks.stop!.duration).toBe(await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--orbit-period").trim()));

  // A card's rays are the same mark in eight paths, spread over the whole cycle: each starts a different eighth in
  // (a negative delay), so the swell travels round the ring and no ray jumps when the animation loops.
  const rays = await page.locator(".rays path").evaluateAll((paths) =>
    paths.map((path) => ({
      name: getComputedStyle(path).animationName,
      delay: Number.parseFloat(getComputedStyle(path).animationDelay),
      duration: Number.parseFloat(getComputedStyle(path).animationDuration),
    })),
  );
  expect(rays, "the live card wears eight rays").toHaveLength(8);
  expect([...new Set(rays.map((ray) => ray.name))]).toEqual(["ray-fade"]);
  expect(new Set(rays.map((ray) => ray.delay)).size).toBe(8);
  for (const ray of rays) expect(Math.abs(ray.delay)).toBeLessThanOrEqual(ray.duration);

  // Simple bars: the same mark, still. (Reduced motion is the same rule, tested above for the wash.)
  await page.evaluate(() => document.documentElement.removeAttribute("data-fluid-effects"));
  await expect(ring).toHaveCSS("animation-name", "none");
  expect(await page.locator(".status.status-running").evaluate((el) => getComputedStyle(el, "::before").animationName)).toBe("none");
  // The rays animate on their paths, not on their svg: a rule that named the svg alone left them turning.
  expect(await page.locator(".rays path").evaluateAll((paths) => [...new Set(paths.map((path) => getComputedStyle(path).animationName))])).toEqual(["none"]);
  // A loading spinner is progress, not a working mark: an arc held still only dips its opacity, which reads as
  // frozen, so the rule that stills the marks leaves it turning.
  const spinner = await page.evaluate(() => {
    const probe = document.createElement("span");
    probe.className = "spinner";
    document.body.append(probe);
    const name = getComputedStyle(probe).animationName;
    probe.remove();
    return name;
  });
  expect(spinner).toBe("spin");
});

test("the open row's wash wears the indicator's radius and spring", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "the wash's own face");
  await showSidebar(page);
  const wash = page.locator(".session-active-bg:visible").first();
  await expect(wash).toBeVisible();
  await expect.poll(async () => wash.evaluate((el) => el.getAnimations().length)).toBe(0);
  const read = await wash.evaluate((el) => {
    const style = getComputedStyle(el);
    const probe = (property: "border-radius" | "transition-delay", value: string) => {
      const span = document.createElement("span");
      span.style.setProperty(property, value);
      document.body.append(span);
      const computed = getComputedStyle(span).getPropertyValue(property);
      span.remove();
      return computed;
    };
    const root = getComputedStyle(document.documentElement);
    return {
      radius: style.borderTopLeftRadius,
      control: probe("border-radius", "var(--r-control)"),
      duration: style.transitionDuration,
      timing: style.transitionTimingFunction,
      lag: root.getPropertyValue("--dur-lag").trim(),
      spring: root.getPropertyValue("--spring-indicator").trim(),
    };
  });
  // The list, the tabs and the settings rail are one indicator: one radius, one spring, one tempo.
  expect(read.radius).toBe(read.control);
  // Chromium's own engine words the same token as ".38s"; compare the times, not the strings.
  expect([...new Set(read.duration.split(",").map((part) => Number.parseFloat(part)))]).toEqual([Number.parseFloat(read.lag)]);
  // The indicator's own spring (--spring-indicator), a linear() oscillator: its 5.5% overshoot names it, and
  // a plain ease-out could not carry that stop.
  expect(read.timing).toMatch(/^linear\(/);
  expect(read.timing).toContain("1.055 45.2%");
  expect(read.spring).toContain("1.055 45.2%");
  // Dragging the panel's edge re-places the wash every frame: no spring while that drag is live, or it trails the
  // rows it marks. (A jump from a row the viewport had left snaps too — Sidebar.tsx's data-placing.)
  await page.evaluate(() => document.body.classList.add("is-resizing"));
  expect(await wash.evaluate((el) => getComputedStyle(el).transitionDuration)).toBe("0s");
  await page.evaluate(() => document.body.classList.remove("is-resizing"));
  expect(await wash.evaluate((el) => getComputedStyle(el).transitionDuration)).not.toBe("0s");
});

test("the wash lands at once where it has no move to follow, and glides when a row above it moves the open one", async ({ page, request }) => {
  // The wash's own frames, recorded from the app's boot: a first placement wears data-placing and lands with no
  // spring. (Set on every render, it switched the spring off for the case it exists for — a row inserted above the
  // open one, which moves the wash with no new target.)
  await page.addInitScript(() => {
    const seen = new WeakSet<Element>();
    const found: Array<{ placing: string | null; duration: string }> = [];
    (window as unknown as { __washPlacements: typeof found }).__washPlacements = found;
    const record = () => {
      for (const el of document.querySelectorAll<HTMLElement>(".session-active-bg")) {
        if (seen.has(el) || el.hasAttribute("hidden")) continue;
        seen.add(el);
        found.push({ placing: el.getAttribute("data-placing"), duration: getComputedStyle(el).transitionDuration });
      }
    };
    new MutationObserver(record).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ["hidden", "data-placing"] });
  });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "the wash's first placement");
  // A second chat, so the open row can be the older one of the two: a chat started later then lands above it.
  await newChat(page);
  await sendAndWait(page, "the row the wash follows");
  await showSidebar(page);
  const wash = page.locator(".session-active-bg:visible").first();
  await expect(wash).toBeVisible();
  const first = await page.evaluate(() => (window as unknown as { __washPlacements: Array<{ placing: string | null; duration: string }> }).__washPlacements[0] ?? null);
  expect(first, "the wash's first placement was recorded").not.toBeNull();
  expect(first!.placing, "the first placement wears data-placing").toBe("true");
  expect(first!.duration, "so it lands at once, with no spring").toBe("0s");
  const older = page.getByRole("complementary", { name: "Sessions" }).locator(".session-item", { hasText: "the wash's first placement" }).first();
  await older.locator(".session").click();
  await expect(page.getByTestId("user-prompt").filter({ hasText: "the wash's first placement" })).toBeVisible();
  await showSidebar(page);

  // A chat started through the app's own API in this folder: its row is newer, so it lands above the open one and the
  // wash moves without changing rows. Each frame of that window is sampled: a re-place (data-placing) lands the box at
  // once, so a glide is what proves the spring was left on.
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json()) as { id: string };
  const made = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  const capture = await wash.evaluateHandle((el) => {
    const result = { tops: [] as number[], placed: false };
    const observer = new MutationObserver((records) => {
      result.placed ||= records.some((record) => record.oldValue !== null) || el.hasAttribute("data-placing");
    });
    observer.observe(el, { attributes: true, attributeOldValue: true, attributeFilter: ["data-placing"] });
    el.addEventListener("transitionrun", (event) => {
      if (!(event instanceof TransitionEvent) || event.target !== el || event.propertyName !== "top") return;
      const transition = el.getAnimations().find((animation) => animation instanceof CSSTransition && animation.transitionProperty === "top");
      const duration = transition?.effect?.getComputedTiming().duration;
      const time = transition?.currentTime;
      if (!transition || time == null || typeof duration !== "number") return;
      // Sample the native spring even if Chromium skips paints between its endpoints.
      try {
        result.tops = [0, 0.25, 0.5, 1].map((fraction) => {
          transition.currentTime = fraction * duration;
          return el.getBoundingClientRect().top;
        });
      } finally {
        transition.currentTime = time;
      }
    });
    return result;
  });
  await request.post(`/api/chats/${made.chatId}/messages`, { data: { text: "a row above the open one", mode: "normal" } });
  // A running chat's row lives in the Working section, which is a list of its own: once the run settles, its row lands
  // in this one, above the open row.
  await expect
    .poll(async () => ((await (await request.get(`/api/chats/${made.chatId}`)).json()) as { status: string }).status, { timeout: 25_000 })
    .toBe("idle");
  await expect.poll(async () => new Set((await capture.jsonValue()).tops).size, {
    message: "the native top transition moves the same wash through intermediate positions",
  }).toBeGreaterThan(2);
  const order = await page.evaluate(() => {
    const rows = [...document.querySelectorAll(".session-item")].map((el) => ({ title: el.querySelector(".session-title")?.textContent ?? "", top: Math.round(el.getBoundingClientRect().top) }));
    const active = document.querySelector<HTMLElement>(".session.is-active");
    const wash = document.querySelector(".session-active-bg:not([hidden])");
    return {
      inserted: rows.find((r) => r.title === "a row above the open one")?.top ?? null,
      open: active ? Math.round(active.getBoundingClientRect().top) : null,
      moved: wash?.getAttribute("data-moved") ?? null,
    };
  });
  expect(order.inserted, "the new row is in this list").not.toBeNull();
  expect(order.inserted!, "and it sits above the open row").toBeLessThan(order.open!);
  // It ends on the row's own box: the spring's last frames settle there (the row's entrance and the sub-pixel
  // spring leave a px or two of travel, so the poll waits for the rest).
  await expect
    .poll(() =>
      page.evaluate(() => {
        const active = document.querySelector<HTMLElement>(".session.is-active");
        const wash = document.querySelector<HTMLElement>(".session-active-bg:not([hidden])");
        return active && wash ? Math.round(wash.getBoundingClientRect().top - active.getBoundingClientRect().top) : 99;
      }),
    )
    .toBe(0);
  expect(order.moved, "no row changed: the CSS spring carried it").toBe("false");
  expect((await capture.jsonValue()).placed, "the wash was never re-placed for it").toBe(false);
  await capture.dispose();
});
