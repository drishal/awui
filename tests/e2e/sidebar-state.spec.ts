// Section rows state their Needs-you / Working status once: the mark in the meta slot, plus the age.
// Elsewhere the age may carry a state word. A list of one harness draws no leading column at all, so the
// mark a row's state wears is never on its left edge. Unread is weight and full ink, with visually hidden
// supporting text for assistive technology, not a second accent dot. See docs/ui.md.
import { expect, type Page, test } from "@playwright/test";
import { alwaysShowTabs, chooseHarness, newChat, send, sendAndWait, showSidebar, signInAndOpen, useProjectsView } from "./helpers.js";

// The strip from the first chat on: these tests read or press its tabs.
test.beforeEach(({ page }) => alwaysShowTabs(page));

const sidebar = (page: Page) => page.getByRole("complementary", { name: "Sessions" });
const row = (page: Page, title: string) => sidebar(page).locator(".session-item", { hasText: title }).first();

/** A theme colour as the browser paints it (a token can be a hex, a mix, or a color() function). */
const painted = (page: Page, token: string): Promise<string> =>
  page.evaluate((name) => {
    const ctx = (document.createElement("canvas").getContext("2d") as CanvasRenderingContext2D);
    const probe = document.createElement("span");
    probe.style.color = getComputedStyle(document.documentElement).getPropertyValue(name);
    document.body.append(probe);
    ctx.fillStyle = getComputedStyle(probe).color;
    probe.remove();
    ctx.fillRect(0, 0, 1, 1);
    const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data;
    return `rgb(${r}, ${g}, ${b})`;
  }, token);

test("a row waiting in Needs you wears the amber mark, and its age stays muted", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask please approve the state row");
  await expect(page.getByTestId("approval-card")).toBeVisible();
  // Off the asking tab: only an inactive session belongs in the section above the list.
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await sendAndWait(page, "ordinary state row");
  await showSidebar(page);
  // One harness in the list, chosen here rather than read from whatever the suite left open: the mark rule
  // follows it.
  await chooseHarness(page, "Fake");

  const waiting = page.getByTestId("needs-group").locator(".session-item", { hasText: "ask please approve the state row" });
  // One harness in the list: no mark column, so the amber dot stands in the meta slot, in front of the age.
  await expect(page.getByTestId("needs-group")).toHaveAttribute("data-marks", "none");
  await expect(waiting.locator(".session-meta > .session-asking-dot")).toBeVisible();
  await expect(waiting.locator(".session > .session-asking-dot")).toHaveCount(0);
  await expect(waiting.locator(".session-state")).toHaveCount(0);
  // Hovering hands the row's age to the ⋯, never its state: with no leading column the dot is the only mark the
  // row has, so hiding the whole meta slot left the row saying nothing about why it needs you.
  await waiting.hover();
  await expect(waiting.locator(".session-meta > .session-asking-dot")).toBeVisible();
  await expect(waiting.locator(".session-meta > .session-time")).toHaveCSS("opacity", "0");
  await page.mouse.move(900, 600);
  // The section's head and the row's dot are the state's cues, so the age keeps the muted ink (the amber
  // age beside the amber dot and the amber heading said one fact three times).
  const rowMuted = await page.evaluate(() => {
    const probe = document.createElement("span");
    probe.style.color = "var(--muted-text)";
    document.querySelector(".sidebar")?.append(probe);
    const colour = getComputedStyle(probe).color;
    probe.remove();
    return colour;
  });
  await expect(waiting.locator(".session-time")).toHaveCSS("color", rowMuted);
  // Needs-you and idle titles share the same full width; the old state word and gutter are gone.
  const ordinary = row(page, "ordinary state row");
  const widths = await Promise.all([waiting, ordinary].map((item) => item.locator(".session-title").evaluate((el) => el.getBoundingClientRect().width)));
  expect(widths[0]).toBe(widths[1]);
  expect(widths[0]).toBeGreaterThan(200);
  // The section's head keeps its mark slot even with no mark column under it: the icon lines up with the search
  // field's left inner edge, the label follows it, and the count ends where the ages do.
  const columns = await page.getByTestId("needs-group").evaluate((group) => {
    const box = (sel: string) => group.querySelector(sel)?.getBoundingClientRect();
    const [icon, label, count, mark, title, age] = [".section-icon", ".section-name", ".group-count", ".session-meta > .session-asking-dot", ".session-title", ".session-meta"].map(box);
    const search = document.querySelector(".sidebar .search-field") as HTMLElement | null;
    const searchStyle = search && getComputedStyle(search);
    const searchBox = search?.getBoundingClientRect();
    return icon && label && count && mark && title && age && searchBox && searchStyle
      ? {
        iconLeft: icon.left,
        iconRight: icon.right,
        markLeft: mark.left,
        label: label.left,
        title: title.left,
        count: count.right,
        age: age.right,
        searchLeft: searchBox.left,
        // The field's left inner edge: its box plus its own padding-left, where its placeholder starts.
        searchEdge: searchBox.left + Number.parseFloat(searchStyle.paddingLeft),
      }
      : null;
  });
  expect(columns, "the section has a head and a row").not.toBeNull();
  const c = columns as NonNullable<typeof columns>;
  // The icon is the head's alignment mark, so it keeps the head's mark slot: it lines up with the search field's
  // left inner edge, never left of the field's own box, and the label follows it.
  expect(Math.abs(c.iconLeft - c.searchEdge), "the head's icon lines up with the search field's left inner edge").toBeLessThanOrEqual(2);
  expect(c.iconLeft, "and never hangs into the panel's gutter past the field").toBeGreaterThanOrEqual(c.searchLeft - 0.5);
  expect(c.label, "the head's label follows its icon").toBeGreaterThanOrEqual(c.iconRight);
  expect(Math.abs(c.count - c.age)).toBeLessThanOrEqual(0.5);
  expect(c.markLeft, "the row's state mark sits before the age, inside the row").toBeGreaterThan(c.title);
  // No green "live" dot: being open on this server is not a state the list paints.
  await expect(sidebar(page).locator(".live-dot")).toHaveCount(0);
});

test("an unread row is heavier at full ink, not another dot", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // Settled first: a running row sits in the (open) Working section and moves when it ends, which would
  // replace the very element these reads hold.
  await sendAndWait(page, "the unread one");
  await newChat(page);
  await sendAndWait(page, "the read one");
  await showSidebar(page);
  // The read one is the chat on screen; the unread one is not, so its title is the dimmed read ink.
  const target = row(page, "the unread one");
  const ink = () => target.locator(".session-title").evaluate((el) => ({ weight: getComputedStyle(el).fontWeight, color: getComputedStyle(el).color, row: el.closest(".session")?.className ?? "" }));
  expect((await ink()).weight, "a read title is regular weight").toBe("400");
  const readColor = (await ink()).color;
  // One step below full ink, not two: at 78% half the list read as disabled beside the bold rows (86% of the
  // text ink measures 11.2:1 on the panel in dark and 16.9:1 in light).
  const readInk = await page.evaluate(() => {
    const probe = document.createElement("span");
    probe.style.color = "color-mix(in srgb, var(--text) 86%, var(--muted-text))";
    document.querySelector(".sidebar")?.append(probe);
    const colour = getComputedStyle(probe).color;
    probe.remove();
    return colour;
  });
  expect(readColor, "a read title sits at 86% of the text ink").toBe(readInk);

  await target.locator(".session").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Mark unread" }).click();
  await expect.poll(async () => (await ink()).weight).toBe("600");
  const unread = await ink();
  expect(unread.row).toContain("is-unread");
  expect(unread.color, "an unread title takes the row's full ink").not.toBe(readColor);
  expect(unread.color, "and it is the theme's own text colour").toBe(await painted(page, "--text"));
  await expect(target.locator(".session-unread")).toHaveCount(0);
  await expect(target.locator(".visually-hidden", { hasText: "Unread" })).toHaveCount(1);
  await target.locator(".session").click();
  await expect(target.locator(".session-title")).toHaveCSS("font-weight", "400");
  await expect(target.locator(".visually-hidden", { hasText: "Unread" })).toHaveCount(0);
});
