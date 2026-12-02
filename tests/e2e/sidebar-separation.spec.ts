import { type ChildProcess, execFileSync, spawn } from "node:child_process";
// Sidebar rows keep one pitch: 36px, or 54px with a subline on a fine pointer. A two-line title takes
// the full row; the right end of its subline holds the age, which fades out on hover
// for the ⋯ that takes its place, so the title never changes width under the pointer.
// A one-line title keeps the age beside it, and hover swaps the ⋯ for that age.
// Unread is title weight, never an accent dot; section rows do not repeat their section's
// state word. A project group states a common branch on its head, not on every child.
//
// Compact keeps one 28px line: the title (flex 1 1 auto, never below 96px), the project's name as a suffix
// of at most 56px, and a stable age slot that hover trades for the ⋯. The title takes every spare pixel and
// the suffix yields first; the suffix holds one fact, so beside a state the agent set the project's name is
// not drawn at any width, and under a 224px rail it goes altogether, while a branch or the state stays. The
// tests below measure the contract.
import { mkdirSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { chooseHarness, newChat, send, sendAndWait, showAllProjects, showSidebar, signInAndOpen, useProjectsView } from "./helpers.js";

/** Longer than the row can hold: the title must be cut, not wrapped. */
const LONG_TITLE =
  "a session title long enough to want a third line in the two-hundred-pixel sidebar rail, which it must not take, because one line is the whole rhythm of this list";

/** A stubbed status's width inside a compact suffix before the project stopped being drawn beside it (measured
 *  at 57f5405f): the project kept its 24px floor and the sentence gave way around it. The fact is wider now. */
const WAS_FACT_WIDTH: Record<number, number> = { 236: 10.7, 292: 62.9, 340: 62.9 };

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
    if (await sidebar(page).locator(".focus-switch").count()) await showAllProjects(page);
    await expect(sidebar(page).locator('.project-group[data-testid="project-group"]').first()).toBeVisible();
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
    // No indent: a folder's rows span the head's own box. The head's alignment mark is its badge, not its name:
    // with no mark column under the head, the badge keeps the head's own mark slot, so it lines up with the
    // search field's left inner edge and the name follows it, a mark slot and its gap right of the rows' titles.
    expect(Math.abs(e.rowLeft - e.headLeft), "a folder's rows are not indented under it").toBeLessThanOrEqual(1);
    expect(Math.abs(e.rowRight - e.headRight), "a folder's rows span the list").toBeLessThanOrEqual(1);
    expect(e.badgeRight, "the badge ends at or before the edge its name starts on").toBeLessThanOrEqual(e.name + 0.5);
    // The badge is the alignment mark, so it takes the head's own mark slot: its left edge is the search field's
    // left inner edge, and it never crosses the field's own box into the panel's gutter.
    expect(Math.abs(e.badgeLeft - e.searchEdge), "the badge lines up with the search field's left inner edge").toBeLessThanOrEqual(2);
    expect(e.badgeLeft, "and never sits left of the search field").toBeGreaterThanOrEqual(e.searchLeft - 0.5);
    expect(e.chevronLeft, "the fold chevron follows the name").toBeGreaterThan(e.nameRight);
  });

  test("a one-harness folder draws no mark column: its arrow, titles and Show more share one edge", async ({ page, request }) => {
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

    const edges = () =>
      page.evaluate(() => {
        const left = (el: Element | null | undefined) => (el ? Math.round(el.getBoundingClientRect().left * 10) / 10 : null);
        const list = document.querySelector(".focus-group");
        const row = list?.querySelector(".session")?.getBoundingClientRect();
        const title = list?.querySelector(".session-title")?.getBoundingClientRect();
        const more = list?.querySelector(".show-more") as HTMLElement | null;
        return {
          row: left(list?.querySelector(".session")),
          title: left(list?.querySelector(".session-title")),
          name: left(document.querySelector(".focus-head .project-name")),
          arrow: left(document.querySelector(".focus-head .focus-back-chevron")),
          // The button's own box: the target and its focus ring hang in the gutter, and the list's clip starts there.
          back: left(document.querySelector(".focus-head .focus-back")),
          // The button's face (its glyph, wash and ring), the switch's edge it stops at, and who answers either side.
          borrow: (() => {
            const button = document.querySelector<HTMLElement>(".focus-head .focus-back");
            const label = document.querySelector<HTMLElement>(".focus-head .project-name");
            const sw = document.querySelector<HTMLElement>(".focus-head .focus-switch");
            if (!button || !label || !sw) return null;
            const box = button.getBoundingClientRect();
            const nameLeft = label.getBoundingClientRect().left;
            const y = box.top + box.height / 2;
            const who = (x: number) => {
              const at = document.elementFromPoint(x, y);
              if (at === null) return "none";
              if (at === button || button.contains(at)) return "back";
              if (at === sw || sw.contains(at)) return "switch";
              return at.tagName.toLowerCase();
            };
            const face = getComputedStyle(button, "::before");
            return {
              boxWidth: Math.round(box.width * 10) / 10,
              faceWidth: Math.round(Number.parseFloat(face.width) * 10) / 10,
              nameLeft,
              atEdge: who(box.left + 0.5),
              twoLeft: who(nameLeft - 2),
              onName: who(nameLeft + 1),
              faceRight: box.left + Number.parseFloat(face.width),
              faceOutline: `${face.outlineStyle} ${face.outlineWidth}`,
            };
          })(),
          more: more ? Math.round((more.getBoundingClientRect().left + Number.parseFloat(getComputedStyle(more).paddingLeft)) * 10) / 10 : null,
          inset: row && title ? Math.round((title.left - row.left) * 10) / 10 : null,
          marks: list ? list.querySelectorAll(".session > .harness-dot, .session > .working-ring, .session > .session-asking-dot").length : -1,
        };
      });

    // The list is one harness: no column, no blank cell. The folder's name starts on the titles' edge, and the
    // back arrow hangs in the panel's own gutter left of it — whole, since the list's clip goes out to that gutter.
    const roomy = await edges();
    expect(roomy.marks, "no row holds a leading mark of its own").toBe(0);
    expect(roomy.inset, "the titles start on the row's own 10px padding").toBeCloseTo(10, 0);
    expect(Math.abs((roomy.name ?? 0) - (roomy.title ?? 0)), "the folder's name starts on the titles' edge").toBeLessThanOrEqual(2);
    expect(roomy.arrow, "the back arrow hangs in the gutter, off the words").toBeLessThan((roomy.title ?? 0) - 2);
    expect(roomy.arrow, "and the panel's clip never cuts it").toBeGreaterThanOrEqual(0);
    // The whole target, not just its glyph: hung by the panel's gutter, so its left edge is the clip's own edge and
    // the focus ring drawn inside it is whole too.
    expect(roomy.back, "the back button's own box starts inside the clip").toBeGreaterThanOrEqual(0);
    // The button is its face: --sid-pad + --sid-edge wide (22px on a mouse, 18px at the compact pitch), under the
    // 24px target floor. The full-size equivalent is the switch's menu, whose first item is "All projects" — the
    // same action at a menu row's size — so the small target here has a large twin a click away.
    expect(roomy.borrow?.boxWidth ?? 0, "the button is exactly as wide as the face it paints").toBeCloseTo(roomy.borrow!.faceWidth, 0);
    expect(roomy.borrow!.boxWidth, "and narrower than the 24px floor, with the menu's 'All projects' beside it").toBeLessThan(24);
    expect(roomy.borrow?.atEdge, "its left end is the button's").toBe("back");
    expect(roomy.borrow?.twoLeft, "2px left of the name's edge is still the back button").toBe("back");
    expect(roomy.borrow?.onName, "the name's own first pixels open the switch").toBe("switch");
    // Nothing the button paints may cross that edge: its face (the hover wash and the focus ring) is a ::before
    // that stops on it.
    expect(roomy.borrow!.faceRight, "the button's face stops at the name's edge").toBeLessThanOrEqual(roomy.borrow!.nameLeft + 0.5);
    // The menu the switch opens starts with the same action at full size.
    await page.locator(".focus-head .focus-switch").click();
    await expect(page.getByRole("menu", { name: "Project" }).getByRole("menuitem").first()).toHaveText(/All projects/);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menu", { name: "Project" })).toHaveCount(0);
    expect(Math.abs((roomy.more ?? 0) - (roomy.title ?? 0)), "'Show more' starts on the titles' edge").toBeLessThanOrEqual(2);

    // The rail's own gutter is even on both sides at every pitch: only the marks' side needs room, and it takes
    // it from the rows' text edge, never from the panel's other padding.
    const padding = () =>
      page.locator(".sidebar").evaluate((el) => {
        const style = getComputedStyle(el);
        return { left: Math.round(Number.parseFloat(style.paddingLeft) * 10) / 10, right: Math.round(Number.parseFloat(style.paddingRight) * 10) / 10 };
      });
    expect(await padding(), "the panel's padding is 12px on both sides").toEqual({ left: 12, right: 12 });

    // The ring is drawn on the face, not on the box, and its outer edge keeps a pixel clear of the name.
    const focusRing = async (label: string) => {
      await page.keyboard.press("Tab");
      await sidebar(page).locator(".focus-head .focus-back").focus();
      await expect
        .poll(() => page.evaluate(() => document.querySelector(".focus-head .focus-back")?.matches(":focus-visible") ?? false), `${label}: the back button takes the keyboard ring`)
        .toBe(true);
      const paint = await page.evaluate(() => {
        const back = document.querySelector<HTMLElement>(".focus-head .focus-back");
        const name = document.querySelector<HTMLElement>(".focus-head .project-name");
        if (!back || !name) return null;
        const own = getComputedStyle(back);
        const face = getComputedStyle(back, "::before");
        const box = back.getBoundingClientRect();
        return {
          ownOutline: `${own.outlineStyle} ${own.outlineWidth}`,
          ownShadow: own.boxShadow,
          faceOutline: `${face.outlineStyle} ${face.outlineWidth}`,
          faceRight: box.left + Number.parseFloat(face.width),
          ringRight: box.left + Number.parseFloat(face.width) + Math.min(0, Number.parseFloat(face.outlineOffset || "0")),
          nameLeft: name.getBoundingClientRect().left,
        };
      });
      expect(paint, `${label}: the head is on screen`).not.toBeNull();
      expect(paint!.ownOutline, `${label}: the button draws no ring of its own`).toMatch(/^none /);
      expect(paint!.ownShadow, `${label}: and no page-gap shadow either`).toBe("none");
      expect(paint!.faceOutline, `${label}: the ring is the face's`).toBe("solid 2px");
      expect(paint!.faceRight, `${label}: its right edge sits at or before the name's`).toBeLessThanOrEqual(paint!.nameLeft + 0.5);
      expect(paint!.nameLeft - paint!.ringRight, `${label}: and the ring keeps a clear pixel before the name`).toBeGreaterThanOrEqual(1);
    };
    await focusRing("comfortable");

    // One face on hover, and drawn under the words: the head paints no background of its own, its ::before is the
    // only ink (from the panel's edge, where the back button hangs, to the row's end) and it is the head's first
    // positioned child, so the words paint over it. The frame is read back from the browser: 5px in and 40px in
    // are the same pixel, where the button's bubble used to darken the first 18px, and the name's own box spans a
    // wide range of luminance because its letters are drawn over that face. The switch's menu has its own check
    // above: it still opens and takes clicks, which an isolated head would have broken.
    const oneFace = async (label: string) => {
      // Hover alone: the keyboard focus (and so the ring) is given back first, so the frame is the face and nothing
      // else. The ring has its own check above.
      await page.evaluate(() => (document.activeElement instanceof HTMLElement ? document.activeElement.blur() : undefined));
      await page.locator(".focus-head .focus-back").hover();
      const head = page.locator(".focus-head");
      expect(await head.evaluate((el) => getComputedStyle(el).backgroundColor), `${label}: the head paints no background of its own`).toBe("rgba(0, 0, 0, 0)");
      expect(await head.evaluate((el) => getComputedStyle(el).isolation), `${label}: and it stays out of the stacking business, so the switch's menu is not trapped under the rows`).toBe("auto");
      const box = await head.boundingBox();
      expect(box, `${label}: the head's own box`).not.toBeNull();
      // From page x=0 — the panel's edge, where the back button hangs — so the strip its own bubble used to darken
      // is in the frame, and two points on the head's line are the same face.
      const clip = { x: 0, y: Math.round(box!.y), width: Math.ceil(box!.x + box!.width), height: Math.ceil(box!.height) };
      const shot = (await page.screenshot({ clip })).toString("base64");
      const pixels = await page.evaluate(
        async ({ b64, width }) => {
          const img = new Image();
          img.src = `data:image/png;base64,${b64}`;
          await img.decode();
          const canvas = document.createElement("canvas");
          canvas.width = img.naturalWidth;
          canvas.height = img.naturalHeight;
          const ctx = canvas.getContext("2d");
          const name = document.querySelector<HTMLElement>(".focus-head .project-name");
          if (!ctx || !name) return null;
          ctx.drawImage(img, 0, 0);
          const nameBox = name.getBoundingClientRect();
          const dpr = img.naturalWidth / width;
          const at = (x: number, y: number) => Array.from(ctx.getImageData(Math.round(x * dpr), Math.round(y * dpr), 1, 1).data).slice(0, 3) as number[];
          const luminance = ([r, g, b]: number[]) => 0.2126 * (r ?? 0) + 0.7152 * (g ?? 0) + 0.0722 * (b ?? 0);
          // The name's own column, top to bottom: its letters are drawn over the face, so its range is wide.
          const strip = ctx.getImageData(Math.round(nameBox.left * dpr), 0, Math.max(1, Math.round(nameBox.width * dpr)), img.naturalHeight);
          let min = Infinity;
          let max = -Infinity;
          for (let i = 0; i < strip.data.length; i += 4) {
            const value = luminance([strip.data[i] ?? 0, strip.data[i + 1] ?? 0, strip.data[i + 2] ?? 0]);
            min = Math.min(min, value);
            max = Math.max(max, value);
          }
          // Two pixels on the face's top edge, above the name's line box: one at the panel's edge, one 40px in.
          return { edge: at(5, 2), inside: at(40, 2), spread: max - min };
        },
        { b64: shot, width: clip.width },
      );
      expect(pixels, `${label}: the head's own frame`).not.toBeNull();
      for (const channel of [0, 1, 2]) {
        expect(Math.abs((pixels!.edge[channel] ?? 0) - (pixels!.inside[channel] ?? 0)), `${label}: one face across the head's left end (channel ${channel})`).toBeLessThanOrEqual(3);
      }
      expect(pixels!.spread, `${label}: and the folder's letters are drawn over that face`).toBeGreaterThanOrEqual(60);
    };
    await oneFace("comfortable");

    // Compact density takes 2px off the row's padding: the whole list moves with it, still one edge.
    await page.evaluate(() => document.documentElement.setAttribute("data-density", "compact"));
    await expect.poll(async () => (await edges()).inset ?? 0, "the compact row's padding is 8px").toBeCloseTo(8, 0);
    const tight = await edges();
    expect(Math.abs((tight.name ?? 0) - (tight.title ?? 0)), "the name keeps that edge at compact density").toBeLessThanOrEqual(2);
    expect(tight.arrow, "the arrow still hangs whole in the gutter there").toBeGreaterThanOrEqual(0);
    expect(tight.back, "and so does the whole target at compact density").toBeGreaterThanOrEqual(0);
    expect(tight.borrow?.boxWidth ?? 0, "and at the compact pitch the button is its 18px face").toBeCloseTo(tight.borrow!.faceWidth, 0);
    expect(tight.borrow?.twoLeft, "the compact pitch keeps 2px of back before the name").toBe("back");
    expect(tight.borrow?.onName, "and hands the name's own pixels to the switch").toBe("switch");
    expect(tight.borrow!.faceRight, "the face stops at the name's edge there too").toBeLessThanOrEqual(tight.borrow!.nameLeft + 0.5);
    expect(await padding(), "the compact pitch keeps the same even 10px gutter").toEqual({ left: 10, right: 10 });
    await focusRing("compact density");
    await oneFace("compact density");
    expect(Math.abs((tight.more ?? 0) - (tight.title ?? 0)), "'Show more' keeps that edge at compact density").toBeLessThanOrEqual(2);
    await page.evaluate(() => document.documentElement.removeAttribute("data-density"));
    // And under a thumb: a coarse pointer drops the comfortable gutter, so its own gutter is the 10px one.
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
    await expect.poll(() => page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(true);
    await expect
      .poll(async () => {
        const borrow = (await edges()).borrow;
        return borrow ? `${borrow.boxWidth === borrow.faceWidth}|${borrow.twoLeft}|${borrow.onName}` : "none";
      }, "a thumb's button is its face, and the name's first pixels are still the switch's")
      .toBe("true|back|switch");
    const thumb = (await edges()).borrow;
    expect(thumb!.faceRight, "a thumb's face stops at the name's edge").toBeLessThanOrEqual(thumb!.nameLeft + 0.5);
    await focusRing("coarse pointer");
    await expect.poll(padding, "a thumb's panel keeps the same even gutter").toEqual({ left: 10, right: 10 });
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
    await item.locator(".session").hover();
    await expect(item.locator(".session-more")).toHaveCSS("opacity", "1");
    await expect(item.locator(".session-sub .session-meta > .session-time")).toHaveCSS("opacity", "0", { timeout: 2000 });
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
    const before = await item.evaluate((el) => {
      const title = el.querySelector(".session-title")?.getBoundingClientRect();
      const meta = el.querySelector(".session-meta")?.parentElement?.getBoundingClientRect();
      const sub = el.querySelector(".session-sub")?.getBoundingClientRect();
      return title && meta && sub ? { width: title.width, titleBottom: title.bottom, metaTop: meta.top, metaRight: meta.right, subTop: sub.top, subBottom: sub.bottom } : null;
    });
    expect(before).not.toBeNull();
    await item.locator(".session").hover();
    await expect(item.locator(".session-more")).toHaveCSS("opacity", "1");
    await expect(item.locator(".session-sub .session-meta > .session-time")).toHaveCSS("opacity", "0", { timeout: 2000 });
    const now = await item.evaluate((el) => {
      const button = el.querySelector(".session-more")?.getBoundingClientRect();
      const title = el.querySelector(".session-title") as HTMLElement | null;
      const metaEl = el.querySelector(".session-sub .session-meta > .session-time");
      const sessionEl = el.querySelector(".session");
      return button && title && metaEl && sessionEl ? { left: button.left, right: button.right, centre: button.top + button.height / 2, bottom: button.bottom, metaOpacity: getComputedStyle(metaEl).opacity, mask: getComputedStyle(title).maskImage, titlePadding: getComputedStyle(title).paddingRight, titleWidth: title.getBoundingClientRect().width, padding: getComputedStyle(sessionEl).paddingRight } : null;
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
    expect(now?.centre ?? 0).toBeGreaterThan(before?.titleBottom ?? 0);
    expect(Math.abs((now?.centre ?? 0) - (((before?.subTop ?? 0) + (before?.subBottom ?? 0)) / 2))).toBeLessThanOrEqual(1.5);
    expect(now?.right ?? 0).toBeGreaterThanOrEqual(before?.metaRight ?? 0);
    expect((await item.locator(".session-more").boundingBox())?.width).toBe(28);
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

// The other look a page can choose (config.yml's `sidebar_style: compact`): the tight rows older versions
// drew. The suite's own server has no settings folder, so the attribute is set on <html> here, which is
// exactly what App.tsx does from the setting; saving the setting from the dialog gets its own server.
test.describe("the compact rows", () => {
  test("compact is 28px and one line, with the project as a suffix after the title", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "compact row one");

    const item = row(page, "compact row one").first();
    await page.evaluate(() => document.documentElement.setAttribute("data-sidebar", "compact"));
    await expect(page.locator("html")).toHaveAttribute("data-sidebar", "compact");

    const box = (await item.boundingBox()) as { height: number } | null;
    expect(Math.round((box as { height: number }).height), "a compact row is one 28px line").toBe(28);
    expect((await lineOf(item.locator(".session"))).content, "compact draws no divider").toBe("none");
    // The subline is a suffix on that line, not a second one: the title ends left of the project's name.
    const placed = await item.evaluate((el) => {
      const title = el.querySelector(".session-title")?.getBoundingClientRect();
      const sub = el.querySelector(".session-sub-name")?.getBoundingClientRect();
      return title && sub ? { titleBottom: title.bottom, subTop: sub.top, titleRight: title.right, subLeft: sub.left } : null;
    });
    expect(placed, "the row carries its project").not.toBeNull();
    const suffix = placed as { titleBottom: number; subTop: number; titleRight: number; subLeft: number };
    expect(suffix.subTop, "one line: the suffix starts on the title's own line").toBeLessThan(suffix.titleBottom);
    expect(suffix.subLeft).toBeGreaterThanOrEqual(suffix.titleRight);
    // The suffix is one bounded box: the project's name wears a 56px cap (a px cap, not a share of the line:
    // a percentage cap on a content-sized track resolved to its floor, which cut "drishal-notes" and left
    // 30px of dead column beside it).
    const suffixBox = await item.locator(".session-sub-name").evaluate((el) => ({ width: el.getBoundingClientRect().width, max: getComputedStyle(el).maxWidth }));
    expect(suffixBox.max, "the suffix's own cap").toBe("96px");
    const projectCap = await item.locator(".session-sub-project").evaluate((el) => ({ max: getComputedStyle(el).maxWidth, width: el.getBoundingClientRect().width }));
    expect(projectCap.max, "the project's name gives way at 56px").toBe("56px");
    expect(projectCap.width).toBeLessThanOrEqual(56.5);
    // The title keeps a sensible share of the line: at least 96px, and every spare pixel.
    const titleWidth = await item.locator(".session-title").evaluate((el) => el.getBoundingClientRect().width);
    expect(titleWidth, "the title's own floor").toBeGreaterThanOrEqual(95.5);
    // A second row whose title is wider than the line: the suffix keeps one position, so the project names
    // form a column beside the age. Hugging the title put a short row's suffix 98px left of a long one's.
    await newChat(page);
    await sendAndWait(page, "compact long row");
    await send(page, `/rename ${LONG_TITLE}`);
    // The row takes the new title when the list refreshes: measure the two once it is there.
    const long = row(page, "a session title long enough").first();
    await expect(long).toBeVisible();
    const rights = await page.evaluate(() =>
      [...document.querySelectorAll(".flat-group .session-item")].flatMap((el) => {
        const right = el.querySelector(".session-sub-name")?.getBoundingClientRect().right;
        return right === undefined ? [] : [right];
      }),
    );
    expect(rights.length, "both compact rows carry a suffix").toBeGreaterThanOrEqual(2);
    expect(Math.max(...rights) - Math.min(...rights), "the suffix has one position").toBeLessThanOrEqual(0.5);
    // The title gives way first, with its own ellipsis, left of the suffix.
    const titleBox = await long.locator(".session-title").evaluate((el) => ({ client: el.clientWidth, scroll: el.scrollWidth }));
    expect(titleBox.scroll, "the long title is cut, not wrapped").toBeGreaterThan(titleBox.client);
    expect(await long.locator(".session-title").evaluate((el) => el.clientHeight), "one line").toBeLessThanOrEqual(19);
    // The age at the line's end gets the same slot as ⋯ on hover, not a third column.
    await item.locator(".session").hover();
    await expect(item.locator(".session-meta > .session-time")).toHaveCSS("opacity", "0", { timeout: 2000 });
    await expect(item.locator(".session-more")).toHaveCSS("opacity", "1");
    // Off again is the separated look, whole: the setting only swaps rows.
    await page.evaluate(() => document.documentElement.removeAttribute("data-sidebar"));
    const back = (await item.boundingBox()) as { height: number } | null;
    expect(Math.round((back as { height: number }).height)).toBe(54);
  });

  test("a long project's name is cut, and the title keeps its own 96px", async ({ page, request }) => {
    // A folder whose name is wider than the suffix's 56px, on a 232px rail: the width where the grid this
    // replaced gave the title exactly 96px and the suffix 44px of "drish…".
    const root = process.env.AWUI_E2E_ROOT as string;
    const folder = path.join(root, "drishal-notes-archive");
    mkdirSync(folder, { recursive: true });
    const ws = (await (await request.post("/api/workspaces/open", { data: { path: folder } })).json()) as { id: string };
    const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: "a compact row out of a long project name", mode: "normal" } });
    await page.addInitScript(() => window.localStorage.setItem("awui.sidebarWidth", JSON.stringify(232)));
    await signInAndOpen(page);
    await showSidebar(page);
    await page.evaluate(() => document.documentElement.setAttribute("data-sidebar", "compact"));
    const longRow = row(page, "a compact row out of a long project name").first();
    await expect(longRow).toBeVisible();
    const fit = await longRow.evaluate((el) => {
      const title = el.querySelector(".session-title") as HTMLElement;
      const project = el.querySelector(".session-sub-project") as HTMLElement;
      return { title: title.getBoundingClientRect().width, project: project.getBoundingClientRect().width, projectScroll: project.scrollWidth };
    });
    // The project's name stops at 56px and ellipsises there; the title keeps its own 96px floor, so the title
    // is never the part that gives way to fit a project name beside a full age.
    expect(fit.project, "the project's name is cut at 56px").toBeLessThanOrEqual(56.5);
    expect(fit.projectScroll, "a long project name ellipsises inside its box").toBeGreaterThan(fit.project);
    expect(fit.title, "the title keeps its floor").toBeGreaterThanOrEqual(95.5);
    await page.evaluate(() => document.documentElement.removeAttribute("data-sidebar"));
  });

  test("at the 236px floor the suffix yields, so every row's age keeps one column", async ({ page, request }) => {
    // The narrowest rail a desktop resizer gives. A row whose project hit its 56px cap used to make the line
    // wider than the body it sits in (189px inside 183), so its age sat 6px right of every other row's: the
    // suffix has to give way to the age's column, not overflow past it.
    const root = process.env.AWUI_E2E_ROOT as string;
    const rows = [
      { folder: "a-project-name-longer-than-the-suffix-cap", text: "a long-foldered row whose title wants the whole line at the narrowest rail" },
      { folder: "rings", text: "a short-foldered row whose title wants the whole line at the narrowest rail" },
    ];
    for (const one of rows) {
      const folder = path.join(root, one.folder);
      mkdirSync(folder, { recursive: true });
      const ws = (await (await request.post("/api/workspaces/open", { data: { path: folder } })).json()) as { id: string };
      const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
      await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: one.text, mode: "normal" } });
    }
    await page.addInitScript(() => window.localStorage.setItem("awui.sidebarWidth", JSON.stringify(236)));
    await signInAndOpen(page);
    await showSidebar(page);
    await page.evaluate(() => document.documentElement.setAttribute("data-sidebar", "compact"));
    for (const one of rows) await expect(row(page, one.text.slice(0, 24)).first(), "the row is in the list").toBeVisible();
    const measured = await page.evaluate(() =>
      [...document.querySelectorAll(".session-item")]
        .filter((el) => el.querySelector(".session-sub-project") !== null)
        .map((el) => {
          const body = el.querySelector(".session-body") as HTMLElement;
          const slot = el.querySelector(".session-slot") as HTMLElement;
          return { edge: Math.round(slot.getBoundingClientRect().right * 10) / 10, over: body.scrollWidth - body.clientWidth, put: el.querySelector(".session-sub-project")?.textContent ?? "" };
        }),
    );
    expect(measured.length, "two tagged rows at least").toBeGreaterThanOrEqual(2);
    expect(new Set(measured.map((m) => m.put)).size, "a long project's name and a short one's").toBeGreaterThanOrEqual(2);
    const edges = measured.map((m) => m.edge);
    expect(Math.max(...edges) - Math.min(...edges), "one age column, at 236px").toBeLessThanOrEqual(0.5);
    expect(Math.max(...measured.map((m) => m.over)), "no row overflows the line it is drawn in").toBeLessThanOrEqual(0.5);
    await page.evaluate(() => document.documentElement.removeAttribute("data-sidebar"));
  });

  test("under a 224px rail the project's name goes and the fact beside it stays", async ({ page, request }) => {
    // Two folders and one repository on a feature branch: at 200px a project's name alone is 7-12px of
    // ellipsis — no word at all — while a branch is what tells the row from its siblings.
    const root = process.env.AWUI_E2E_ROOT as string;
    const folder = path.join(root, "drishal-notes-narrow");
    mkdirSync(folder, { recursive: true });
    execFileSync("git", ["init", "-q", "-b", "feature/sidebar-compact"], { cwd: folder, stdio: "ignore" });
    execFileSync("git", ["-c", "user.name=E2E", "-c", "user.email=e2e@example.com", "commit", "-q", "--allow-empty", "-m", "first"], { cwd: folder, stdio: "ignore" });
    const ws = (await (await request.post("/api/workspaces/open", { data: { path: folder } })).json()) as { id: string };
    const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: "a row on a narrow rail", mode: "normal" } });
    // A folder with no repository: its row's suffix is the project's name and nothing else.
    const plain = path.join(root, "drishal-notes-plain");
    mkdirSync(plain, { recursive: true });
    const plainWs = (await (await request.post("/api/workspaces/open", { data: { path: plain } })).json()) as { id: string };
    const plainChat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: plainWs.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${plainChat.chatId}/messages`, { data: { text: "a row in a plain folder", mode: "normal" } });

    await signInAndOpen(page);
    await showSidebar(page);
    // The resizer stops at 236px, so no saved width gets a desktop rail under 224px; a very narrow phone drawer
    // can. Set the rail's width token directly (CSSOM, not an inline style attribute) to stand in for it.
    await page.evaluate(() => {
      document.documentElement.setAttribute("data-sidebar", "compact");
      (document.querySelector(".app") as HTMLElement).style.setProperty("--sidebar-w", "200px");
    });
    const narrowRow = row(page, "a row on a narrow rail").first();
    await expect(narrowRow).toBeVisible();
    // The class is the sidebar's own measurement of the rail, and it lands a frame after the token: wait for
    // it, or the row is read in the state before it (the project still 24px wide, the title still on its floor).
    await expect(page.locator(".sidebar"), "the rail has measured itself narrow").toHaveClass(/is-narrow/);
    const parts = await narrowRow.evaluate((el) => {
      const title = el.querySelector(".session-title") as HTMLElement;
      const project = el.querySelector(".session-sub-project") as HTMLElement;
      const branch = el.querySelector(".session-sub-branch") as HTMLElement | null;
      const row = el.querySelector(".session") as HTMLElement;
      return {
        rail: document.querySelector(".sidebar")?.getBoundingClientRect().width ?? 0,
        title: title.getBoundingClientRect().width,
        project: { display: getComputedStyle(project).display, width: project.getBoundingClientRect().width },
        branch: branch ? { display: getComputedStyle(branch).display, text: branch.textContent, width: branch.getBoundingClientRect().width } : null,
        name: row.getAttribute("aria-description") ?? "",
      };
    });
    expect(Math.round(parts.rail), "the rail is at the narrow width this is about").toBe(200);
    expect(parts.project.width, "the project's name is not drawn").toBeLessThanOrEqual(1.5);
    expect(parts.project.display, "clipped, not display:none: the name stays in the accessible name").not.toBe("none");
    expect(parts.branch?.display, "the branch is a fact the row keeps").not.toBe("none");
    expect(parts.branch?.text).toBe("feature/sidebar-compact");
    expect(parts.branch?.width ?? 0, "a long branch ellipsises at 56px").toBeLessThanOrEqual(56.5);
    expect(parts.title, "the title keeps its own floor").toBeGreaterThanOrEqual(95.5);
    // The project is still named: the row's own title, its hover card and its accessible name carry it.
    expect(parts.name).toContain("drishal-notes-narrow");
    await expect(narrowRow.locator(".session")).toHaveAccessibleName(/drishal-notes-narrow/);

    // The plain row: its name is gone, and the title takes the 20px it held (96 → 116 at this width).
    const plainBits = await row(page, "a row in a plain folder")
      .first()
      .evaluate((el) => {
        const title = el.querySelector(".session-title") as HTMLElement;
        const project = el.querySelector(".session-sub-project") as HTMLElement;
        return { title: title.getBoundingClientRect().width, project: { display: getComputedStyle(project).display, width: project.getBoundingClientRect().width } };
      });
    expect(plainBits.project.width, "a lone project name is not drawn under 224px").toBeLessThanOrEqual(1.5);
    expect(plainBits.title, "the title takes the room it had").toBeGreaterThanOrEqual(110);
    await expect(row(page, "a row in a plain folder").first().locator(".session"), "the clipped name is still in the accessible name").toHaveAccessibleName(/drishal-notes-plain/);
    await page.evaluate(() => document.documentElement.removeAttribute("data-sidebar"));
  });

  // The agent's own sentence is a status, not a place: at the rail's floor it is longer than the suffix box
  // that caps it at 96px. A nowrap box's min-content is the whole sentence, so with a min-content floor the
  // fact stayed 440px wide inside the box and pushed the project's name out of the row (its left edge 585 on a
  // 236px rail), cutting the words mid-glyph with no ellipsis and taking the age with them.
  test("a long status ends inside its row at 236, 292 and 340px, active or not", async ({ page }) => {
    const status = "DeepSeek research, live Pi audit, and two-model council review all finished cleanly";
    // The listing is the one reader of an agent's status line: stand one in for the two rows below, the way
    // the orchestration `set_status` tool would set it. Nothing else in the payload changes.
    await page.route("**/api/sessions*", async (route) => {
      const response = await route.fetch();
      const json = (await response.json()) as { sessions?: { title?: string; agentStatus?: unknown }[] };
      for (const s of json.sessions ?? []) {
        if ((s.title ?? "").includes("compact status")) s.agentStatus = { state: "done", comment: status, at: Date.now() };
      }
      await route.fulfill({ response, json });
    });
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "compact status row");
    await newChat(page);
    await sendAndWait(page, "compact status other");
    await showSidebar(page);
    await row(page, "compact status row")
      .first()
      .click();
    await page.evaluate(() => document.documentElement.setAttribute("data-sidebar", "compact"));
    await expect(page.locator("html")).toHaveAttribute("data-sidebar", "compact");

    /** Every fact the row draws has to end inside the row: the line, the suffix's box and the age's slot. */
    const overflowing = async (width: number) => {
      return page.evaluate((w) => {
        const list = [...document.querySelectorAll(".sidebar .session")] as HTMLElement[];
        const over: { title: string; w: number; part: string; over: number }[] = [];
        for (const el of list) {
          const title = el.querySelector(".session-title")?.textContent ?? "";
          const rect = el.getBoundingClientRect();
          const padding = parseFloat(getComputedStyle(el).paddingRight);
          // The row's own box bounds its ink. The active row's wash is the same box, but it is drawn by a
          // glide that can still be settling: measuring it caught a 1.6px transform, not a word out of place.
          const edge = rect.right - padding;
          for (const part of [".session-title-line", ".session-sub-name", ".session-slot"]) {
            const box = el.querySelector(part)?.getBoundingClientRect();
            if (box && box.right > edge + 0.5) over.push({ title, w, part, over: Math.round((box.right - edge) * 10) / 10 });
          }
          // The suffix's own box cuts what does not fit: a piece left outside it is a piece nobody sees.
          const suffix = el.querySelector(".session-sub-name")?.getBoundingClientRect();
          for (const part of [".session-sub-fact", ".session-sub-project"]) {
            const piece = el.querySelector(part)?.getBoundingClientRect();
            if (suffix && piece && piece.right > suffix.right + 0.5) over.push({ title, w, part, over: Math.round((piece.right - suffix.right) * 10) / 10 });
          }
        }
        return over;
      }, width);
    };

    const measure = async (view: string) => {
      for (const width of [236, 292, 340]) {
        await page.evaluate((w) => (document.querySelector(".app") as HTMLElement).style.setProperty("--sidebar-w", `${w}px`), width);
        // The rail's own measurement lands a frame after the token: measure the row once it is that wide, and
        // once the active row's wash (a box the list measures and writes itself) has caught up with it.
        await expect.poll(() => page.locator(".sidebar").evaluate((el) => Math.round(el.getBoundingClientRect().width)), `the rail is ${width}px (${view})`).toBe(width);
        await expect
          .poll(
            () =>
              page.evaluate(() => {
                // A list with no active row keeps a hidden wash of its own (0×0): the drawn one is the one to read.
                const wash = [...document.querySelectorAll(".sidebar .session-active-bg")].map((el) => el.getBoundingClientRect()).find((r) => r.width > 0)?.right;
                const active = document.querySelector(".sidebar .session.is-active")?.getBoundingClientRect().right;
                return wash === undefined || active === undefined ? true : Math.abs(wash - active) <= 0.5;
              }),
            `the active row's wash caught up at ${width}px (${view})`,
          )
          .toBe(true);
        expect(await overflowing(width), `every row's words end inside it at ${width}px (${view})`).toEqual([]);
        // The suffix holds one fact, not two: beside the agent's own status the project is not drawn at any
        // width (a clipped 1px box, so its words stay in the row's name) and the sentence takes the room. It
        // kept its 24px floor before this, and the fact gave way around it: 10.7px at 236, 62.9px above it.
        if (view === "recent") {
          const pieces = await active.evaluate((el) => {
            const widthOf = (sel: string) => Math.round((el.querySelector(sel)?.getBoundingClientRect().width ?? 0) * 10) / 10;
            return { fact: widthOf(".session-sub-fact"), project: widthOf(".session-sub-project"), name: el.textContent ?? "", projectName: el.querySelector(".session-sub-project")?.textContent ?? "" };
          });
          if (width === 236) {
            expect(pieces.fact, "a status fact in Recent gets the same meaningful text budget as Projects' plain agent line").toBeGreaterThan(55.5);
            await expect(active.locator(".session-body.has-sub > .session-title-line"), "only fact-bearing rows lend the title's floor").toHaveCSS("min-width", "80px");
          }
          expect(pieces.project, `the project is not drawn beside a fact at ${width}px`).toBeLessThanOrEqual(1.5);
          expect(pieces.fact, `the fact takes the suffix's room at ${width}px`).toBeGreaterThan(WAS_FACT_WIDTH[width] ?? 0);
          await expect(active.locator(":scope > .session > .session-project-mark"), "no mark cell is left to carry the project's badge").toHaveCount(0);
          await expect(active.locator(".project-badge:visible"), "its one project mark stays on the project's name line").toHaveCount(1);
          expect(pieces.name, "a clipped project keeps its words in the accessible name").toContain(pieces.projectName);
          // The row's description says what the drawn line cuts: the agent's whole sentence and the project.
          const tooltip = (await active.locator(".session").first().getAttribute("aria-description")) ?? "";
          expect(tooltip, "the row's title carries the agent's status").toContain(status);
          expect(tooltip, "the row's title carries the project").toContain(pieces.projectName);
        }
      }
    };

    // The row the listing gives the status to: its suffix is the fact, and the age is the verdict.
    const active = sidebar(page).locator(".session-item.is-active, .session-item:has(.session.is-active)").first();

    // Recent: the status is the tag line's fact, before the project's name.
    await measure("recent");
    // The age keeps the row's one column, and the agent's verdict is the word in it.
    await expect(active.locator(".session-slot"), "the active row keeps its age").toBeVisible();
    await expect(active.locator(".session-slot")).toHaveText("Done");
    // Projects: the same status, drawn as the row's one plain suffix text.
    await useProjectsView(page);
    await page.reload();
    await page.evaluate(() => document.documentElement.setAttribute("data-sidebar", "compact"));
    await row(page, "compact status row")
      .first()
      .click();
    await measure("projects");
    // Direct agent text must ellipsize inside this cap: a flex wrapper hid its overflow at a word edge.
    // Anonymous flex text never ellipsized before. The proper block text now ellipsizes within this cap;
    // measure that fitted box instead of a DOM range (a range can include text that is hidden by ellipsis).
    await expect(active.locator(".session-sub.session-agent > .session-sub-name")).toHaveCSS("display", "block");
    const fact = await active.locator(".session-sub.session-agent > .session-sub-name").evaluate((el) => ({
      client: el.clientWidth,
      scroll: el.scrollWidth,
      overflow: getComputedStyle(el).textOverflow,
      white: getComputedStyle(el).whiteSpace,
      surplus: el.scrollWidth - el.clientWidth,
    }));
    expect(fact.overflow, "plain agent text actually ellipsizes rather than clipping").toBe("ellipsis");
    expect(fact.white, "the status sentence remains one bounded line").toBe("nowrap");
    expect(fact.surplus, "an overlong plain agent sentence is permitted inside its own ellipsis cap").toBeGreaterThan(0);
    await page.evaluate(() => (document.querySelector(".app") as HTMLElement).style.setProperty("--sidebar-w", "236px"));
    await expect.poll(() => page.locator(".sidebar").evaluate((el) => Math.round(el.getBoundingClientRect().width)), "the rail is at its floor").toBe(236);
    await expect.poll(() => active.locator(".session-sub.session-agent > .session-sub-name").evaluate((el) => el.getBoundingClientRect().width), "a plain agent status borrows the title's spare floor, not the age's space").toBeGreaterThan(55.5);
    await active.locator(".session-sub.session-agent > .session-sub-name").screenshot({ path: "/tmp/awui-sidebar-climb/r13/agent-after.png" });
    await active.locator(".session-sub.session-agent > .session-sub-name").screenshot({ path: "/tmp/awui-sidebar-climb/r12/projects-agent-wide-after.png" });
    await page.evaluate(() => document.documentElement.removeAttribute("data-sidebar"));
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
