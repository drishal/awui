import { type ChildProcess, spawn } from "node:child_process";
// Sidebar rows keep one pitch: 36px, or 54px with a subline on a fine pointer. A two-line title takes
// the full row; the right end of its subline holds the age, which fades out on hover
// for the ⋯ that takes its place, so the title never changes width under the pointer.
// A one-line title keeps the age beside it, and hover swaps the ⋯ for that age.
// Unread is title weight, never an accent dot; section rows do not repeat their section's
// state word. A project group states a common branch on its head, not on every child.
//
// Compact keeps one 28px line: the title and its age, a project badge only where the project changes from the
// row above, quiet marks for a finished or running chat, and days that fold. Everything else a row knows is
// in its hover card and its accessible name.
import { mkdirSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { type APIRequestContext, expect, type Locator, type Page, test } from "@playwright/test";
import { chooseHarness, newChat, send, sendAndWait, showAllProjects, showSidebar, signInAndOpen, useProjectsView } from "./helpers.js";

/** Longer than the row can hold: the title must be cut, not wrapped. */
const LONG_TITLE =
  "a session title long enough to want a third line in the two-hundred-pixel sidebar rail, which it must not take, because one line is the whole rhythm of this list";

const sidebar = (page: Page) => page.getByRole("complementary", { name: "Sessions" });
const row = (page: Page, title: string) => sidebar(page).locator(".session-item", { hasText: title });

/** A row's own `::before`, as the browser resolves it: `content` says whether anything is drawn at all. */
const lineOf = (session: Locator) => session.evaluate((el) => ({ content: getComputedStyle(el, "::before").content }));

/** A row's own box, in the list it is drawn in. */
async function rowBox(title: string, page: Page): Promise<{ height: number }> {
  const box = await row(page, title)
    .first()
    .evaluate((el) => el.getBoundingClientRect().height);
  return { height: Math.round(box) };
}

/**
 * The pitch of the rows a selector draws: each row's height, and the gap to the row right under it. Only
 * adjacent session rows are paired, so a date heading or the show-more row never skews a gap.
 */
async function pitchIn(page: Page, selector: string): Promise<{ heights: number[]; gaps: number[] }> {
  return page.evaluate((sel) => {
    const rows = [...document.querySelectorAll(`${sel} .session-item`)];
    const heights = rows.map((el) => Math.round(el.getBoundingClientRect().height));
    const gaps = rows.flatMap((el) => {
      const next = el.nextElementSibling;
      if (!next?.classList.contains("session-item")) return [];
      return [Math.round(next.getBoundingClientRect().top - el.getBoundingClientRect().bottom)];
    });
    return { heights, gaps };
  }, selector);
}

test.describe("the separated rows", () => {
  test("one line at 36px inside a project, 54px with its tag in the flat list, no divider", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "older pitch row");
    await newChat(page);
    await sendAndWait(page, "pitch row in the sidebar");
    await showSidebar(page);

    // The flat list: this row carries its project as a tag, which is its subline, so it stands 54px tall.
    const item = row(page, "pitch row in the sidebar").first();
    await expect(item.locator(".session-sub")).toBeVisible();
    expect(await rowBox("pitch row in the sidebar", page), "a row with its tag is 54px").toEqual({ height: 54 });
    // The pitch of the whole list: one 2px step from row to row, and every row one line (54 here, since
    // every row of the flat list carries its project).
    const pitch = await pitchIn(page, ".flat-group");
    expect(new Set(pitch.heights)).toEqual(new Set([54]));
    expect(new Set(pitch.gaps), "rows sit 2px apart").toEqual(new Set([2]));
    expect((await lineOf(item.locator(".session"))).content, "no hairline joins two rows").toBe("none");
    // The tag is the project's badge and its name, on one line under the title.
    await expect(item.locator(".session-sub .project-badge")).toHaveCount(1);
    await expect(item.locator(".session-sub")).toContainText("alpha");

    // The grouped view: inside its own project the row has nothing to add, so it is one 36px line.
    await useProjectsView(page);
    await page.reload();
    await showSidebar(page);
    // The grouped view: one folder head (focused, or plain with a single project), and the row under it.
    await expect(sidebar(page).locator(".flat-group")).toHaveCount(0);
    await expect(sidebar(page).locator(".project-group").first()).toBeVisible();
    const grouped = row(page, "pitch row in the sidebar").first();
    await expect(grouped.locator(".session-sub")).toHaveCount(0);
    const box = (await grouped.boundingBox()) as { height: number } | null;
    expect(Math.round((box as { height: number }).height), "a one-line row is 36px").toBe(36);
  });

  test("the rows sit on a 12px gutter and a one-harness list keeps one text edge with no mark column", async ({ page, request }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    const root = process.env.AWUI_E2E_ROOT as string;
    const beta = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/beta` } })).json()) as { id: string };
    const other = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: beta.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${other.chatId}/messages`, { data: { text: "a second folder head", mode: "normal" } });
    // Nothing said yet, so this session has no date: the list draws its labelled bucket under the run of what
    // was done last, which is the heading this test measures. It is made in alpha, not beta: another spec counts
    // beta's rows.
    const alpha = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json()) as { id: string };
    await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: alpha.id } });
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "one shared title edge");
    // One harness, chosen here rather than read from whatever the suite left open: the mark rule follows it.
    await chooseHarness(page, "Fake");
    await showSidebar(page);
    await expect(sidebar(page).locator(".date-divider").first()).toBeVisible();
    const flat = await page.evaluate(() => {
      const sidebar = document.querySelector(".sidebar")?.getBoundingClientRect();
      const first = document.querySelector(".sidebar .session")?.getBoundingClientRect();
      const title = document.querySelector(".sidebar .session-title")?.getBoundingClientRect();
      const date = document.querySelector(".sidebar .date-divider") as HTMLElement | null;
      const dateStyle = date && getComputedStyle(date);
      return sidebar && first && title && date && dateStyle ? {
        rowGutter: first.left - sidebar.left,
        titleInset: title.left - first.left,
        dateEdge: date.getBoundingClientRect().left + Number.parseFloat(dateStyle.paddingLeft) - sidebar.left,
      } : null;
    });
    expect(flat, "a row and a date heading are drawn").not.toBeNull();
    expect(flat?.rowGutter ?? 0, "the rows sit on the panel's 12px gutter").toBeCloseTo(12, 0);
    // One harness: no identity to repeat down the list, so there is no mark column and the titles start on the
    // row's own 10px padding (16px further left than a column would leave them).
    expect(flat?.titleInset ?? 0, "the titles start on the row's own padding").toBeCloseTo(10, 0);
    const marked = await sidebar(page).locator(".session", { hasText: "one shared title edge" }).evaluate((el) => {
      const badge = el.querySelector(".session-sub > .project-badge");
      if (!(badge instanceof HTMLElement)) return null;
      return {
        marks: el.querySelectorAll(":scope > .harness-dot, :scope > .working-ring, :scope > .session-asking-dot").length,
        count: el.querySelectorAll(".project-badge").length,
        font: getComputedStyle(badge).fontSize,
      };
    });
    expect(marked, "no mark cell, and the one project badge on the subline").toEqual({ marks: 0, count: 1, font: "9px" });
    expect(flat?.dateEdge ?? 0, "a date label starts on the titles' edge").toBeCloseTo(22, 0);

    await useProjectsView(page);
    await page.reload();
    await showSidebar(page);
    const projectGroup = sidebar(page).getByTestId("project-group").first();
    const focused = sidebar(page).getByTestId("focused-project");
    // The Projects layout hydrates after the shell; don't probe focus before either layout is present.
    await expect(focused.or(projectGroup).first()).toBeVisible();
    if (await focused.isVisible()) await showAllProjects(page);
    await expect(projectGroup).toBeVisible();
    // A folder head's alignment mark is its badge, not its name: with no mark column under the head the badge
    // takes the head's own mark slot, so it starts where the search field's own inner edge does and the name
    // follows it. The name sits a mark slot and its gap (16px) right of the titles' 22px edge, which is correct.
    const folderEdge = await sidebar(page).locator(".project-group[data-testid='project-group'] .project-head").first().evaluate((head) => {
      const sidebar = document.querySelector(".sidebar")?.getBoundingClientRect();
      const search = document.querySelector(".sidebar .search-field") as HTMLElement | null;
      const searchStyle = search && getComputedStyle(search);
      const searchBox = search?.getBoundingClientRect();
      const badge = head.querySelector(".project-badge")?.getBoundingClientRect();
      if (!sidebar || !searchBox || !searchStyle || !badge) return null;
      return {
        badge: badge.left - sidebar.left,
        searchLeft: searchBox.left - sidebar.left,
        // The field's left inner edge: its box plus its own padding-left, where its placeholder starts.
        searchEdge: searchBox.left - sidebar.left + Number.parseFloat(searchStyle.paddingLeft),
      };
    });
    expect(folderEdge, "a folder head's badge and the search field are both drawn").not.toBeNull();
    const f = folderEdge as { badge: number; searchLeft: number; searchEdge: number };
    expect(Math.abs(f.badge - f.searchEdge), "a folder head's badge lines up with the search field's left inner edge").toBeLessThanOrEqual(2);
    expect(f.badge, "and never hangs past it into the panel's gutter").toBeGreaterThanOrEqual(f.searchLeft - 0.5);
  });

  test("a folder head and its rows share the list's one edge", async ({ page, request }) => {
    await useProjectsView(page);
    // The list is read straight after a menu action: with motion off it is not mid-glide when it is measured.
    await page.emulateMedia({ reducedMotion: "reduce" });
    // Focus mode needs a second project with a session of its own (the suite shares one server).
    const beta = (await (await request.post("/api/workspaces/open", { data: { path: `${process.env.AWUI_E2E_ROOT as string}/beta` } })).json()) as { id: string };
    const other = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: beta.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${other.chatId}/messages`, { data: { text: "aligned row's other project", mode: "normal" } });
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "aligned row under the head");
    await chooseHarness(page, "Fake");
    await showSidebar(page);
    // The all-projects list, whose heads have no back button: a head is the badge, the name, the chevron.
    await expect(page.getByTestId("focused-project")).toBeVisible();
    await showAllProjects(page);
    await expect(page.getByTestId("focused-project")).toHaveCount(0);
    const edge = await page.evaluate(() => {
      const group = [...document.querySelectorAll('[data-testid="project-group"]')].find((el) => el.querySelector(".project-name")?.textContent === "alpha");
      const head = group?.querySelector(".project-head") as HTMLElement | null;
      const badge = head?.querySelector(".project-badge")?.getBoundingClientRect();
      const chevron = head?.querySelector(".group-chevron")?.getBoundingClientRect();
      const name = head?.querySelector(".project-name")?.getBoundingClientRect();
      const title = [...(group?.querySelectorAll(".session-title") ?? [])].find((el) => el.textContent?.includes("aligned row under the head"))?.getBoundingClientRect();
      const item = group?.querySelector(".session-item")?.getBoundingClientRect();
      const search = document.querySelector(".sidebar .search-field") as HTMLElement | null;
      const searchStyle = search && getComputedStyle(search);
      const searchBox = search?.getBoundingClientRect();
      const headBox = head?.getBoundingClientRect();
      if (!badge || !name || !title || !item || !headBox || !chevron || !searchBox || !searchStyle) return null;
      return {
        headLeft: headBox.left,
        name: name.left,
        title: title.left,
        rowLeft: item.left,
        rowRight: item.right,
        headRight: headBox.right,
        badgeLeft: badge.left,
        badgeRight: badge.right,
        chevronLeft: chevron.left,
        nameRight: name.right,
        searchLeft: searchBox.left,
        // The field's left inner edge: its box plus its own padding-left, where its placeholder starts.
        searchEdge: searchBox.left + Number.parseFloat(searchStyle.paddingLeft),
      };
    });
    expect(edge, "the head and the row are both drawn").not.toBeNull();
    const e = edge as { headLeft: number; name: number; title: number; rowLeft: number; rowRight: number; headRight: number; badgeLeft: number; badgeRight: number; chevronLeft: number; nameRight: number; searchLeft: number; searchEdge: number };
    // A folder holds its rows: they sit 14px in, under the guide line that drops from its badge, and still end on
    // the list's right edge. The head's alignment mark is its badge: it lines up with the search field's left inner
    // edge, and the name follows it.
    expect(e.rowLeft - e.headLeft, "a folder's rows are indented under it, inside its guide line").toBeCloseTo(14, 0);
    const line = await page.evaluate(() => {
      const group = [...document.querySelectorAll('[data-testid="project-group"]')].find((el) => el.querySelector(".project-name")?.textContent === "alpha");
      const list = group?.querySelector(".session-sublist");
      const badge = group?.querySelector(".project-badge")?.getBoundingClientRect();
      if (!list || !badge) return null;
      const rule = getComputedStyle(list, "::before");
      const box = list.getBoundingClientRect();
      return { center: box.left + Number.parseFloat(rule.left) + Number.parseFloat(rule.width) / 2, badge: badge.left + badge.width / 2, width: rule.width };
    });
    expect(line?.width, "the guide line is a hairline").toBe("1px");
    expect(Math.abs((line?.center ?? 0) - (line?.badge ?? 99)), "and it drops from the badge's centre").toBeLessThanOrEqual(1);
    expect(Math.abs(e.rowRight - e.headRight), "a folder's rows span the list").toBeLessThanOrEqual(1);
    expect(e.badgeRight, "the badge ends at or before the edge its name starts on").toBeLessThanOrEqual(e.name + 0.5);
    // The badge is the alignment mark, so it takes the head's own mark slot: its left edge is the search field's
    // left inner edge, and it never crosses the field's own box into the panel's gutter.
    expect(Math.abs(e.badgeLeft - e.searchEdge), "the badge lines up with the search field's left inner edge").toBeLessThanOrEqual(2);
    expect(e.badgeLeft, "and never sits left of the search field").toBeGreaterThanOrEqual(e.searchLeft - 0.5);
    expect(e.chevronLeft, "the fold chevron follows the name").toBeGreaterThan(e.nameRight);
  });

  test("a one-harness folder draws no mark column, and its back arrow sits inside the rows' edge", async ({ page, request }) => {
    await useProjectsView(page);
    await page.emulateMedia({ reducedMotion: "reduce" });
    const root = process.env.AWUI_E2E_ROOT as string;
    // Two folders of this test's own: focus mode needs a second folder with a session, and the list it measures
    // has to be long enough to page. Other specs count the sessions of the suite's own folders.
    const mine = path.join(root, "edge-folder");
    const partner = path.join(root, "edge-partner");
    mkdirSync(mine, { recursive: true });
    mkdirSync(partner, { recursive: true });
    const alpha = (await (await request.post("/api/workspaces/open", { data: { path: mine } })).json()) as { id: string };
    const beta = (await (await request.post("/api/workspaces/open", { data: { path: partner } })).json()) as { id: string };
    const other = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: beta.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${other.chatId}/messages`, { data: { text: "the focused folder's other project", mode: "normal" } });
    for (let i = 0; i < 10; i++) {
      const made = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: alpha.id } })).json()) as { chatId: string };
      await request.post(`/api/chats/${made.chatId}/messages`, { data: { text: `edge row ${i}`, mode: "normal" } });
    }

    await signInAndOpen(page, "edge-folder");
    await chooseHarness(page, "Fake");
    await newChat(page);
    await sendAndWait(page, "the row this test opens");
    await showSidebar(page);
    await expect(page.getByTestId("focused-project").locator(".project-name")).toHaveText("edge-folder");
    // Every call has settled, so the folder's own page is what the list draws (a run would sit in its section).
    await expect(sidebar(page).getByTestId("working-group")).toHaveCount(0);
    await expect(sidebar(page).locator(".focus-group")).toHaveAttribute("data-marks", "none");
    await expect(sidebar(page).locator(".focus-group .show-more")).toBeVisible();

    // The head is a header over the rows: the back button sits in its flow, its box starting on the rows' own edge
    // (it used to hang in the panel's gutter, past every other line of the sidebar), then the folder's badge and name.
    const edges = () =>
      page.evaluate(() => {
        const left = (el: Element | null | undefined) => (el ? Math.round(el.getBoundingClientRect().left * 10) / 10 : null);
        const list = document.querySelector(".focus-group");
        const row = list?.querySelector(".session")?.getBoundingClientRect();
        const title = list?.querySelector(".session-title")?.getBoundingClientRect();
        const more = list?.querySelector(".show-more") as HTMLElement | null;
        const back = document.querySelector(".focus-head .focus-back");
        const badge = document.querySelector(".focus-head .focus-switch .project-badge");
        return {
          row: left(list?.querySelector(".session")),
          title: left(list?.querySelector(".session-title")),
          back: left(back),
          backRight: back ? back.getBoundingClientRect().right : null,
          backWidth: back ? back.getBoundingClientRect().width : 0,
          arrow: left(document.querySelector(".focus-head .focus-back-chevron")),
          badge: left(badge),
          badgeRight: badge ? badge.getBoundingClientRect().right : null,
          name: left(document.querySelector(".focus-head .project-name")),
          more: more ? Math.round((more.getBoundingClientRect().left + Number.parseFloat(getComputedStyle(more).paddingLeft)) * 10) / 10 : null,
          inset: row && title ? Math.round((title.left - row.left) * 10) / 10 : null,
          marks: list ? list.querySelectorAll(".session > .harness-dot, .session > .working-ring, .session > .session-asking-dot").length : -1,
        };
      });
    const inside = (e: Awaited<ReturnType<typeof edges>>, label: string) => {
      expect(e.marks, `${label}: no row holds a leading mark of its own`).toBe(0);
      expect(e.back ?? -1, `${label}: the back button never sticks out past the rows' edge`).toBeGreaterThanOrEqual((e.row ?? 0) - 0.5);
      expect(e.arrow ?? -1, `${label}: and its arrow sits inside it`).toBeGreaterThan(e.row ?? 0);
      expect(e.badge ?? -1, `${label}: the folder's badge follows the back button`).toBeGreaterThanOrEqual((e.backRight ?? 0) - 0.5);
      expect(e.name ?? -1, `${label}: and the name follows the badge`).toBeGreaterThanOrEqual((e.badgeRight ?? 0) - 0.5);
      expect(Math.abs((e.more ?? 0) - (e.title ?? 0)), `${label}: 'Show more' starts on the titles' edge`).toBeLessThanOrEqual(2);
    };

    const roomy = await edges();
    expect(roomy.inset, "the titles start on the row's own 10px padding").toBeCloseTo(10, 0);
    expect(roomy.backWidth, "the back button is a whole 24px target").toBeGreaterThanOrEqual(24);
    inside(roomy, "comfortable");
    // The menu the switch opens starts with the same action.
    await page.locator(".focus-head .focus-switch").click();
    await expect(page.getByRole("menu", { name: "Project" }).getByRole("menuitem").first()).toHaveText(/All projects/);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menu", { name: "Project" })).toHaveCount(0);

    // The rail's own gutter is even on both sides at every pitch.
    const padding = () =>
      page.locator(".sidebar").evaluate((el) => {
        const style = getComputedStyle(el);
        return { left: Math.round(Number.parseFloat(style.paddingLeft) * 10) / 10, right: Math.round(Number.parseFloat(style.paddingRight) * 10) / 10 };
      });
    expect(await padding(), "the panel's padding is 12px on both sides").toEqual({ left: 12, right: 12 });
    // The back button takes the keyboard's ring.
    await sidebar(page).locator(".focus-head .focus-back").focus();
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Tab");
    await expect.poll(() => page.evaluate(() => document.querySelector(".focus-head .focus-back")?.matches(":focus-visible") ?? false), "the back button takes the keyboard ring").toBe(true);

    // Compact density takes 2px off the row's padding: the head still sits inside the rows' edge.
    await page.evaluate(() => document.documentElement.setAttribute("data-density", "compact"));
    await expect.poll(async () => (await edges()).inset ?? 0, "the compact row's padding is 8px").toBeCloseTo(8, 0);
    inside(await edges(), "compact density");
    expect(await padding(), "the compact pitch keeps the same even 10px gutter").toEqual({ left: 10, right: 10 });
    await page.evaluate(() => document.documentElement.removeAttribute("data-density"));
    // And under a thumb.
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
    await expect.poll(() => page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(true);
    await expect.poll(padding, "a thumb's panel keeps the same even gutter").toEqual({ left: 10, right: 10 });
    inside(await edges(), "coarse pointer");
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await expect.poll(() => page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(false);
    // The compact style, too: it sets its own pitch, not its own gutter.
    await page.evaluate(() => document.documentElement.setAttribute("data-sidebar", "compact"));
    await expect.poll(padding, "the compact style keeps the same even gutter").toEqual({ left: 10, right: 10 });
    await page.evaluate(() => document.documentElement.removeAttribute("data-sidebar"));

    // A question moves to the meta slot with its word: the ring and the amber dot never take the titles' edge.
    const asking = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: alpha.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${asking.chatId}/messages`, { data: { text: "ask", mode: "normal" } });
    const waiting = sidebar(page).locator(".session-item").filter({ has: page.locator(".session-meta > .session-asking-dot") }).first();
    await expect(waiting, "the amber dot sits in the meta slot").toHaveCount(1);
    await expect(sidebar(page).locator(".session > .session-asking-dot"), "no leading column holds it").toHaveCount(0);

    // A run's ring in the same slot keeps its room under the pointer: with a short age beside it ("0s") the ⋯ that
    // replaces the age is its neighbour, and its glyph must never land on the ring.
    const running = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: alpha.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${running.chatId}/messages`, { data: { text: "slow ring beside the more control", mode: "normal" } });
    const runRow = sidebar(page).locator(".session-item").filter({ has: page.locator(".session-meta > .working-ring") }).first();
    await expect(runRow, "the run's ring sits in the meta slot").toHaveCount(1);
    await runRow.hover();
    const boxes = await runRow.evaluate((el) => {
      const box = (node: Element | null) => {
        const r = node?.getBoundingClientRect();
        return r ? { left: r.left, right: r.right } : null;
      };
      return { ring: box(el.querySelector(".session-meta > .working-ring")), glyph: box(el.querySelector(":scope > .session-more > svg")) };
    });
    expect(boxes.ring, "the row draws its ring").not.toBeNull();
    expect(boxes.glyph, "and its ⋯ takes the age's place").not.toBeNull();
    expect(boxes.glyph!.left, "the ⋯ never reaches the ring").toBeGreaterThanOrEqual(boxes.ring!.right);
  });

  test("a long title stops at one line with an ellipsis, and hover never moves it", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "ellipsis check");
    await send(page, `/rename ${LONG_TITLE}`);
    await showSidebar(page);

    const item = row(page, "a session title long enough").first();
    const title = item.locator(".session-title");
    await expect(title).toBeVisible();
    const box = await title.evaluate((el) => {
      const s = getComputedStyle(el);
      return { client: el.clientHeight, line: Number.parseFloat(s.lineHeight), scroll: el.scrollWidth, width: el.clientWidth, overflow: s.textOverflow, wrap: s.whiteSpace };
    });
    expect(box.client, "one line, never two").toBeLessThanOrEqual(box.line + 1);
    expect(box.overflow).toBe("ellipsis");
    expect(box.wrap).toBe("nowrap");
    expect(box.scroll, "the title the test wrote is wider than the row").toBeGreaterThan(box.width);
    // The words the ellipsis hides are in the row's description (and its hover card; no native title shows a second tooltip), bounded: a
    // session's title is a whole prompt, so the tooltip keeps a caption's worth of it, not the wall itself.
    const tooltip = (await item.locator(".session").getAttribute("aria-description")) ?? "";
    expect(tooltip, "the tooltip keeps the title's first words").toMatch(/^a session title long enough/);
    expect(tooltip.split(" · ")[0], "one part is capped at a caption").toHaveLength(100);
    expect(tooltip, "and says it was cut").toContain("…");
    // Hover gives the ⋯ the age at the subline's end, not 22px of the title: the title's box keeps the
    // width it had, so its own ellipsis does not move and no glyph is cut under the control.
    // The renamed chat can still move up the list under a resting pointer, so the hover is taken again until it holds.
    await expect(async () => {
      await item.locator(".session").hover();
      await expect(item.locator(".session-more")).toHaveCSS("opacity", "1", { timeout: 1000 });
    }).toPass({ timeout: 8000 });
        await expect(item.locator(".session-sub .session-meta > .session-time")).toHaveCSS("opacity", "0", { timeout: 2000 });
        // Compare the two-line layout once its 160ms entrance transform is done.
        await expect(item.locator(".session")).toHaveCSS("transform", "none");
    const after = await title.evaluate((el) => {
      const s = getComputedStyle(el);
      return { width: el.clientWidth, scroll: el.scrollWidth, padding: s.paddingRight, overflow: s.textOverflow };
    });
    expect(after.padding, "no hover gutter on the title").toBe("0px");
    expect(after.width, "the title's box is the same width hovered as not").toBe(box.width);
    expect(after.scroll, "and its words end where they ended").toBe(box.scroll);
    expect(after.overflow).toBe("ellipsis");
  });

  test("a two-line title keeps its width, and the ⋯ takes the age at the subline's end", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "hover keeps the age");
    await showSidebar(page);
    const item = row(page, "hover keeps the age").first();
    await expect(item.locator(".session-body")).toHaveClass(/has-sub/);
    const before = await item.locator(".session-title").boundingBox();
    expect(before).not.toBeNull();
    await item.locator(".session").hover();
    await expect(item.locator(".session-more")).toHaveCSS("opacity", "1");
    await expect(item.locator(".session-sub .session-meta > .session-time")).toHaveCSS("opacity", "0", { timeout: 2000 });
    await expect(item.locator(".session")).toHaveCSS("transform", "none");
    const now = await item.evaluate((el) => {
      const button = el.querySelector(".session-more")?.getBoundingClientRect();
      const title = el.querySelector(".session-title") as HTMLElement | null;
      const metaEl = el.querySelector(".session-sub .session-meta > .session-time");
      const sessionEl = el.querySelector(".session");
      const titleBox = title?.getBoundingClientRect();
      const sub = el.querySelector(".session-sub")?.getBoundingClientRect();
      const meta = metaEl?.parentElement?.getBoundingClientRect();
      return button && title && titleBox && sub && meta && metaEl && sessionEl ? {
        right: button.right, centre: button.top + button.height / 2, width: button.width,
        titleBottom: titleBox.bottom, subCentre: sub.top + sub.height / 2, metaRight: meta.right,
        metaOpacity: getComputedStyle(metaEl).opacity, mask: getComputedStyle(title).maskImage,
        titlePadding: getComputedStyle(title).paddingRight, titleWidth: titleBox.width, padding: getComputedStyle(sessionEl).paddingRight,
      } : null;
    });
    expect(now?.metaOpacity).toBe("0");
    // The title neither fades nor narrows under the pointer: it keeps its whole width and its own ellipsis.
    expect(now?.mask).toBe("none");
    expect(now?.titlePadding).toBe("0px");
    expect(now?.titleWidth).toBe(before?.width);
    // No reserved gutter: the row's right padding stays the list's 10px.
    expect(now?.padding).toBe("10px");
    // The ⋯ sits over the age at the subline's end: its glyph on that line's centre, and the box it covers
    // is the age's own right end.
    // Hover may scroll the list, so all viewport coordinates come from the same frame.
    expect(now).not.toBeNull();
    expect(now!.centre).toBeGreaterThan(now!.titleBottom);
    expect(Math.abs(now!.centre - now!.subCentre)).toBeLessThanOrEqual(1.5);
    expect(now!.right).toBeGreaterThanOrEqual(now!.metaRight);
    expect(now!.width).toBe(28);
  });

  test("a one-line row swaps its age for the ⋯ without moving the title", async ({ page }) => {
    await useProjectsView(page);
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "one line hover row");
    await showSidebar(page);
    const item = row(page, "one line hover row").first();
    await expect(item.locator(".session-body")).not.toHaveClass(/has-sub/);
    const titleBefore = await item.locator(".session-title").boundingBox();
    const age = item.locator(".session-meta > .session-time");
    await item.locator(".session").hover();
    await expect(item.locator(".session-more")).toHaveCSS("opacity", "1");
    await expect(age).toHaveCSS("opacity", "0", { timeout: 2000 });
    expect((await item.locator(".session-title").boundingBox())?.width).toBe(titleBefore?.width);
    // The control replaces its faded age in the same part of the one-line row.
    const boxes = await item.evaluate((el) => {
      const more = el.querySelector(".session-more")?.getBoundingClientRect();
      const meta = el.querySelector(".session-meta")?.parentElement?.getBoundingClientRect();
      return more && meta ? { moreTop: more.top, moreBottom: more.bottom, metaTop: meta.top, metaBottom: meta.bottom } : null;
    });
    expect(boxes?.metaTop).toBeLessThan(boxes?.moreBottom ?? 0);
    expect(boxes?.metaBottom).toBeGreaterThan(boxes?.moreTop ?? 0);
  });
});

test.describe("on touch", () => {
  test("a row is a 44px target and its title still ends with an ellipsis", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "touch row height");
    // Start desktop so the sessions exist; then make the same media query real as on a touch device.
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
    await expect.poll(() => page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(true);
    await showSidebar(page);
    const item = row(page, "touch row height").first();
    const box = (await item.boundingBox()) as { height: number } | null;
    expect(Math.round((box as { height: number }).height)).toBeGreaterThanOrEqual(44);
    const title = item.locator(".session-title");
    await expect(title).toHaveCSS("text-overflow", "ellipsis");
    expect(await title.evaluate((el) => el.clientHeight <= Number.parseFloat(getComputedStyle(el).lineHeight) + 1)).toBe(true);
  });
});

// The other look a page can choose (config.yml's `sidebar_style: compact`): one line per chat. The suite's own
// server has no settings folder, so the attribute is set on <html> here, which is exactly what App.tsx does
// from the setting; saving the setting from the dialog gets its own server.
test.describe("the compact rows", () => {
  const compactOn = (page: Page) => page.evaluate(() => document.documentElement.setAttribute("data-sidebar", "compact"));

  /** A chat in a folder of its own under the workspace root, made through the API. */
  async function chatIn(request: APIRequestContext, folder: string, text: string): Promise<void> {
    const dir = path.join(process.env.AWUI_E2E_ROOT as string, folder);
    mkdirSync(dir, { recursive: true });
    const ws = (await (await request.post("/api/workspaces/open", { data: { path: dir } })).json()) as { id: string };
    const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text, mode: "normal" } });
    // Done before the next one starts: rows stand by when each was last worked in, and runs left going finish in any order.
    await expect.poll(async () => ((await (await request.get(`/api/chats/${chat.chatId}`)).json()) as { status: string }).status, { timeout: 15000 }).toBe("idle");
  }

  test("a row is one 28px line of its title and age, and the rest stays in its name", async ({ page, request }) => {
    await chatIn(request, "compact-line", "compact row one");
    await chatIn(request, "compact-line", LONG_TITLE);
    await signInAndOpen(page);
    await showSidebar(page);
    const item = row(page, "compact row one").first();
    await expect(item).toBeVisible();
    await compactOn(page);
    // Both runs settle first: a settling row leaves Working for its day, 41px lower, and the hover below would
    // then rest on whatever slid under the pointer. Only these two: another test may leave a run open for good.
    for (const mine of [item, row(page, "a session title long enough").first()]) await expect(mine.locator(".session-time.is-elapsed")).toHaveCount(0, { timeout: 15000 });

    await expect.poll(async () => Math.round((await item.boundingBox())!.height), "a compact row is one 28px line").toBe(28);
    expect((await lineOf(item.locator(".session"))).content, "compact draws no divider").toBe("none");
    // The project is not drawn as words, and is still said.
    await expect(item.locator(".session-sub")).toHaveCount(0);
    await expect(item.locator(".session")).toHaveAccessibleName(/compact-line/);

    // Every row's age ends on one column at every rail width, and a long title stops before it.
    const long = row(page, "a session title long enough").first();
    for (const width of [236, 292, 340]) {
      await page.evaluate((w) => (document.querySelector(".app") as HTMLElement).style.setProperty("--sidebar-w", `${w}px`), width);
      await expect.poll(() => sidebar(page).evaluate((el) => Math.round(el.getBoundingClientRect().width))).toBe(width);
      const edges = await sidebar(page).locator(".flat-group .session-slot").evaluateAll((els) => els.map((el) => el.getBoundingClientRect().right));
      expect(Math.max(...edges) - Math.min(...edges), `one age column at ${width}px`).toBeLessThanOrEqual(0.5);
      const cut = await long.evaluate((el) => {
        const title = el.querySelector(".session-title") as HTMLElement;
        return { over: title.scrollWidth - title.clientWidth, height: title.clientHeight, right: title.getBoundingClientRect().right, age: el.querySelector(".session-slot")!.getBoundingClientRect().left, fade: getComputedStyle(title).maskImage };
      });
      expect(cut.over, "the long title runs on").toBeGreaterThan(0);
      expect(cut.height, "on one line").toBeLessThanOrEqual(19);
      expect(cut.right, "and ends before the age").toBeLessThanOrEqual(cut.age);
      expect(cut.fade, "fading out rather than ending in an ellipsis").toContain("gradient");
    }

    // The age and the ⋯ share one place.
    await item.locator(".session").hover();
    await expect(item.locator(".session-meta > .session-time")).toHaveCSS("opacity", "0", { timeout: 2000 });
    await expect(item.locator(".session-more")).toHaveCSS("opacity", "1");
    // Off again is the separated look, whole.
    await page.evaluate(() => document.documentElement.removeAttribute("data-sidebar"));
    await expect.poll(async () => Math.round((await item.boundingBox())!.height)).toBe(54);
  });

  test("a project's badge shows only where the project changes, centred on its row", async ({ page, request }) => {
    await chatIn(request, "badge-first", "badge probe oldest");
    await chatIn(request, "badge-second", "badge probe middle");
    await chatIn(request, "badge-second", "badge probe newest");
    await signInAndOpen(page);
    await showSidebar(page);
    await compactOn(page);
    // Search narrows the list to the three, so another test's rows cannot stand between them.
    await sidebar(page).getByRole("searchbox", { name: "Search sessions" }).fill("badge probe");
    await expect(sidebar(page).locator(".flat-group .session-item")).toHaveCount(3);
    const drawn = await sidebar(page).locator(".flat-group .session-item").evaluateAll((els) =>
      els.map((el) => {
        const badge = el.querySelector(".project-badge")?.getBoundingClientRect();
        const line = el.getBoundingClientRect();
        return badge ? Math.abs(badge.top + badge.height / 2 - (line.top + line.height / 2)) : null;
      }),
    );
    expect(drawn.map((d) => d !== null), "newest, the same project again, then another").toEqual([true, false, true]);
    for (const off of drawn) if (off !== null) expect(off, "the badge is centred on the line").toBeLessThanOrEqual(1);
  });

  test("a finished chat is a dot beside its age, and only what waits on a person is a word", async ({ page, request }) => {
    const states: Record<string, string> = { "quiet probe done": "done", "quiet probe review": "review", "quiet probe blocked": "blocked" };
    for (const text of Object.keys(states)) await chatIn(request, "quiet-states", text);
    // The listing is the one reader of an agent's status line: stand one in, the way `set_status` would set it.
    await page.route("**/api/sessions*", async (route) => {
      const response = await route.fetch();
      const json = (await response.json()) as { sessions?: { title?: string; agentStatus?: unknown }[] };
      for (const s of json.sessions ?? []) if (states[s.title ?? ""]) s.agentStatus = { state: states[s.title ?? ""], comment: "all checked", at: Date.now() };
      await route.fulfill({ response, json });
    });
    await signInAndOpen(page);
    await showSidebar(page);
    await compactOn(page);
    const done = row(page, "quiet probe done").first();
    await expect(done.getByRole("img", { name: "Done" })).toBeVisible();
    await expect(done.locator(".session-time"), "the age stays beside the dot").toBeVisible();
    await expect(done.locator(".session-state")).toHaveCount(0);
    await expect(done.locator(".session"), "the agent's sentence is still said").toHaveAccessibleName(/all checked/);
    await expect(row(page, "quiet probe review").first().locator(".session-state")).toHaveText("Review");
    await expect(row(page, "quiet probe blocked").first().locator(".session-state")).toHaveText("Blocked");
  });

  test("a day folds under its heading, opens again, and stays folded after a reload", async ({ page, request }) => {
    await chatIn(request, "folding-days", "a chat under a folding day");
    await signInAndOpen(page);
    await showSidebar(page);
    await compactOn(page);
    const day = sidebar(page).getByRole("button", { name: /^Today/ });
    const item = row(page, "a chat under a folding day").first();
    await expect(day).toHaveAttribute("aria-expanded", "true");
    await expect(item).toBeVisible();
    await day.click();
    await expect(day).toHaveAttribute("aria-expanded", "false");
    await expect(item).toBeHidden();

    // A search lists its matches wherever they sit.
    const search = sidebar(page).getByRole("searchbox", { name: "Search sessions" });
    await search.fill("folding day");
    await expect(item).toBeVisible();
    await search.fill("");
    await expect(item).toBeHidden();

    await page.reload();
    await showSidebar(page);
    await compactOn(page);
    await expect(day).toHaveAttribute("aria-expanded", "false");
    await day.focus();
    await page.keyboard.press("Enter");
    await expect(item).toBeVisible();
  });

  test("the first page fills a tall panel, and stays at twelve in a short one", async ({ page }) => {
    // Forty idle chats of one day, stood in for in the listing: only the count and the panel's height matter here.
    await page.route("**/api/sessions*", async (route) => {
      const response = await route.fetch();
      const json = (await response.json()) as { workspaces: { id: string }[]; sessions: unknown[] };
      const updatedAt = new Date().toISOString();
      json.sessions = Array.from({ length: 40 }, (_, i) => ({ id: `fill-${i}`, harnessId: "fake", title: `fill ${i}`, updatedAt, workspaceId: json.workspaces[0]!.id }));
      await route.fulfill({ response, json });
    });
    // Rooms other specs made on this server would take the height the rows are counted in.
    await page.route("**/api/rooms", (route) => route.fulfill({ json: [] }));
    const rows = sidebar(page).locator(".flat-group .session-item");
    await page.setViewportSize({ width: 1360, height: 480 });
    await signInAndOpen(page);
    await showSidebar(page);
    await compactOn(page);
    await expect(rows).toHaveCount(12);
    await page.setViewportSize({ width: 1360, height: 1100 });
    await expect.poll(() => rows.count(), "a taller panel draws more").toBeGreaterThan(20);
    const room = await sidebar(page).evaluate((el) => {
      const list = el.querySelector(".session-list") as HTMLElement;
      return list.scrollHeight - list.clientHeight;
    });
    expect(room, "and still does not need to scroll").toBeLessThanOrEqual(1);
    await sidebar(page).getByRole("button", { name: /^Show \d+ more$/ }).click();
    await expect(rows).toHaveCount(40);
  });
});

const SETTINGS_PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 2;

// Its own server, because saving a setting needs a settings folder and the suite's server has none.
test.describe("the sidebar style setting", () => {
  let server: ChildProcess | undefined;
  let base = "";
  let configFile = "";
  let project = "";

  test.beforeAll(async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "awui-sidebar-style-"));
    const root = path.join(dir, "workspaces");
    project = path.join(root, "proj");
    mkdirSync(project, { recursive: true });
    const configDir = path.join(dir, "awui");
    mkdirSync(configDir, { recursive: true });
    configFile = path.join(configDir, "config.yml");
    const env: NodeJS.ProcessEnv = { ...process.env, AWUI_CONFIG_DIR: configDir, AWUI_HARNESSES: "fake,fake-b", WORKSPACE_ROOTS: root };
    for (const key of ["HOST", "PORT", "AUTH_USERNAME", "AUTH_PASSWORD", "AUTH_CREDENTIALS_FILE", "ALLOWED_HOSTS"]) delete env[key];
    env.PORT = String(SETTINGS_PORT);
    env.XDG_STATE_HOME = path.join(dir, "state");
    env.THEME_FILE = path.join(dir, "none.yaml");
    const child = spawn(process.execPath, ["dist/server/server/index.js"], { env, stdio: ["ignore", "pipe", "pipe"] });
    server = child;
    let out = "";
    await new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`server did not start:\n${out}`)), 20_000);
      const onData = (chunk: Buffer) => {
        out += chunk.toString();
        if (out.includes(`Local: http://127.0.0.1:${SETTINGS_PORT}/`)) {
          clearTimeout(timer);
          resolve();
        }
      };
      child.stdout?.on("data", onData);
      child.stderr?.on("data", onData);
      child.once("exit", (code) => reject(new Error(`server exited (${code}):\n${out}`)));
    });
    base = `http://127.0.0.1:${SETTINGS_PORT}`;
  });

  test.afterAll(async () => {
    if (!server || server.exitCode !== null) return;
    const exited = new Promise((resolve) => server?.once("exit", resolve));
    server.kill("SIGTERM");
    await exited;
  });

  test("picking Compact saves sidebar_style, and the next page load carries it", async ({ page }) => {
    // One session for the sidebar to draw, made through the API (this server has its own project folder).
    const opened = await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } });
    const workspaceId = ((await opened.json()) as { id: string }).id;
    const created = await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } });
    const chatId = (JSON.parse(await created.text()) as { chatId: string }).chatId;
    await page.request.post(`${base}/api/chats/${chatId}/messages`, { data: { text: "sidebar style probe", mode: "normal" } });

    await page.goto(`${base}/`);
    await expect(page.locator(".session", { hasText: "sidebar style probe" }).first()).toBeVisible();
    await expect(page.locator("html")).not.toHaveAttribute("data-sidebar", "compact");

    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await expect(settings).toBeVisible();
    await settings.getByRole("tab", { name: "Appearance", exact: true }).click();
    await settings.getByRole("group", { name: "Sidebar" }).getByRole("button", { name: "Compact" }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).toContain("sidebar_style: compact");
    // Applies at once, without a reload.
    await expect(page.locator("html")).toHaveAttribute("data-sidebar", "compact");
    await settings.getByRole("button", { name: "Close" }).click();

    // And on the next page load, from config.yml.
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("data-sidebar", "compact");

    // Back to separated, the default, leaves no setting behind.
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await settings.getByRole("tab", { name: "Appearance", exact: true }).click();
    await settings.getByRole("group", { name: "Sidebar" }).getByRole("button", { name: "Separated" }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).not.toContain("sidebar_style");
    await expect(page.locator("html")).not.toHaveAttribute("data-sidebar", "compact");
  });
});

test("the project switch menu stands on one grid: marks in one column, labels on one edge", async ({ page, request }) => {
  await useProjectsView(page);
  const root = process.env.AWUI_E2E_ROOT as string;
  for (const name of ["alpha", "beta"]) {
    const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/${name}` } })).json()) as { id: string };
    const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: `menu grid ${name}`, mode: "normal" } });
  }
  await page.goto("/");
  await showSidebar(page);
  // The shared server's current folder may not be beta: the search finds a row in any project.
  await page.getByRole("searchbox", { name: "Search sessions" }).fill("menu grid beta");
  await page.locator(".session", { hasText: "menu grid beta" }).first().click();
  await page.getByRole("searchbox", { name: "Search sessions" }).fill("");
  await page.locator(".focus-group .project-toggle").first().click();
  const menu = page.getByRole("menu", { name: "Project" });
  await expect(menu).toBeVisible();
  // Every row's mark (the back chevron, the image glyph, a folder's badge) is centred on one x, and every label (the
  // two commands and each folder's name) starts at one x: before, the badge sat on a line of its own and a path wrapped
  // under it, and the two glyph rows' labels stood 5 px left of the folders'.
  // Every choice, including the folders (menuitemradio) the switch menu checks.
  const rows = await menu.locator('[role^="menuitem"]').evaluateAll((items) =>
    items.map((item) => {
      const box = item.getBoundingClientRect();
      const mark = (item.firstElementChild as Element).getBoundingClientRect();
      const label = (item.querySelector(".project-menu-name") as Element).getBoundingClientRect();
      return { markCentre: mark.left + mark.width / 2 - box.left, labelLeft: label.left - box.left, markMid: mark.top + mark.height / 2 - (box.top + box.height / 2), height: box.height };
    }),
  );
  expect(rows.length).toBeGreaterThanOrEqual(3);
  for (const row of rows) {
    expect(Math.abs(row.markCentre - rows[0]!.markCentre), "marks share a column").toBeLessThanOrEqual(1);
    expect(Math.abs(row.labelLeft - rows[0]!.labelLeft), "labels share an edge").toBeLessThanOrEqual(1);
    expect(Math.abs(row.markMid), "mark is centred in its row").toBeLessThanOrEqual(1.5);
  }
});


test("single-line switch rows centre their labels, marks and counts", async ({ page, request }) => {
  await useProjectsView(page);
  const root = process.env.AWUI_E2E_ROOT as string;
  for (const name of ["alpha", "beta"]) {
    const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/${name}` } })).json()) as { id: string };
    const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: `single line menu ${name}`, mode: "normal" } });
  }
  await page.goto("/");
  await showSidebar(page);
  await page.getByRole("searchbox", { name: "Search sessions" }).fill("single line menu beta");
  await page.locator(".session", { hasText: "single line menu beta" }).first().click();
  // The chat takes the focus as it opens: cleared before that, the box would lose the keystroke to the composer.
  await expect(page.getByRole("textbox", { name: "Message" })).toBeFocused();
  await page.getByRole("searchbox", { name: "Search sessions" }).fill("");
  await page.locator(".focus-group .project-toggle").first().click();
  const menu = page.getByRole("menu", { name: "Project" });
  await expect(menu).toBeVisible();
  const rows = await menu.locator("button:not(:has(.project-menu-path))").evaluateAll((items) => items.map((item) => {
    const label = item.querySelector(".project-menu-name")?.getBoundingClientRect();
    const marks = [...item.querySelectorAll(":scope > .icon, :scope > .project-badge, :scope > .project-menu-meta")].map((el) => el.getBoundingClientRect());
    return label ? { label: label.top + label.height / 2, marks: marks.map((mark) => mark.top + mark.height / 2) } : null;
  }));
  expect(rows.length).toBeGreaterThanOrEqual(2);
  for (const row of rows) {
    expect(row).not.toBeNull();
    for (const centre of row!.marks) expect(Math.abs(centre - row!.label), "one-line label and mark centres").toBeLessThanOrEqual(0.5);
  }
});
