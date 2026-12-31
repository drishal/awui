// The start screen: the main pane with no chat — one question, a box, and the
// agent and folder chips. Nothing spawns until a send.
import { expect, test, type Page } from "@playwright/test";
import { alwaysShowTabs, holdMotion, newChat, openChat, releaseMotion, send, sendAndWait, showSidebar, signInAndOpen, useProjectsView } from "./helpers.js";

// The strip from the first chat on: these tests read or press its tabs.
test.beforeEach(({ page }) => alwaysShowTabs(page));

const box = "Message";
const folderChip = (page: import("@playwright/test").Page) => page.getByRole("button", { name: /^Folder: / });
const tabs = (page: import("@playwright/test").Page) => page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab");

test("a fresh browser lands on the start screen: a box, and a folder chip asking for one", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: /What should Fake work on\?/ })).toBeVisible();
  await expect(page.locator(".chat-title h1")).toHaveText("New chat");
  await expect(page.getByRole("textbox", { name: box })).toBeVisible();
  const chip = folderChip(page);
  await expect(chip).toHaveText(/Choose a folder/);
  await expect(chip).toHaveClass(/is-needed/);
  // No folder is needed to show the start screen, so New chat works at once.
  await showSidebar(page);
  await expect(page.getByRole("button", { name: "New chat", exact: true })).toBeEnabled();
  await page.keyboard.press("Escape");
  // The agent chip lists every harness this server knows.
  await page.getByRole("button", { name: "Agent for this chat" }).click();
  const menu = page.getByRole("listbox", { name: "Agent" });
  await expect(menu.getByRole("option", { name: "Fake", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(menu.getByRole("option", { name: "Fake B" })).toBeVisible();
});

test("the start screen has no orphan divider before its only command group", async ({ page }) => {
  await page.goto("/");
  const commands = page.getByRole("button", { name: "Commands", exact: true });
  await expect(commands).toBeVisible();
  await expect.poll(() => commands.evaluate((el) => getComputedStyle(el, "::before").content)).toBe("none");
});

test("sending with no folder asks for one, keeps the draft, and the next Enter starts the chat", async ({ page }) => {
  await page.goto("/");
  const input = page.getByRole("textbox", { name: box });
  await input.fill("fix the flaky test");
  await input.press("Enter");
  // The folder picker opens; the draft survives the detour.
  const dialog = page.getByRole("dialog", { name: "Choose a project folder" });
  await expect(dialog).toBeVisible();
  // By path: what the Recent and Browse lists hold depends on what other tests opened on the shared server.
  await dialog.getByLabel("Or type a path").fill(`${process.env.AWUI_E2E_ROOT as string}/alpha`);
  await dialog.getByRole("button", { name: "Open", exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(input).toHaveValue("fix the flaky test");
  await expect(page.getByRole("heading", { name: /What should Fake do in alpha\?/ })).toBeVisible();
  // No chat was created by the detour.
  await expect(page.getByTestId("user-prompt")).toHaveCount(0);
  await input.press("Enter");
  await expect(page.getByTestId("user-prompt")).toHaveText(["fix the flaky test"]);
  await expect(page.getByTestId("answer").last()).toContainText("Echo: fix the flaky test");
});

test("typing and Enter create exactly one chat, with its prompt and answer", async ({ page }) => {
  await signInAndOpen(page);
  await expect(page.getByRole("heading", { name: /What should Fake do in alpha\?/ })).toBeVisible();
  const input = page.getByRole("textbox", { name: box });
  await input.fill("hello from the start");
  await input.press("Enter");
  await expect(page.getByTestId("user-prompt")).toHaveText(["hello from the start"]);
  await expect(page.getByTestId("answer").last()).toContainText("Echo: hello from the start");
  // One tab, one session, and the start screen is gone.
  await expect(tabs(page)).toHaveCount(1);
  await expect(page.getByRole("heading", { name: /What should/ })).toHaveCount(0);
  await showSidebar(page);
  await expect(page.locator(".session", { hasText: "hello from the start" })).toBeVisible();
});

test("the start screen picks the model the chat starts on", async ({ page }) => {
  await signInAndOpen(page);
  // The chip reads its list from the harness for this folder; until a pick it names the harness's own default.
  const picker = page.locator(".start-screen").getByTestId("model-picker");
  await expect(picker).toHaveAccessibleName("Model: Fake Echo");
  await expect(page.locator(".start-screen").getByTestId("thinking-picker")).toHaveAccessibleName("Thinking: low");
  await picker.click();
  const dialog = page.getByRole("dialog", { name: "Choose a model" });
  await dialog.getByRole("combobox", { name: "Search models" }).fill("slow");
  await dialog.getByRole("option", { name: /Fake Slow/ }).click();
  await expect(picker).toHaveAccessibleName("Model: Fake Slow");
  await page.getByRole("textbox", { name: box }).fill("on the slow model");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("user-prompt")).toHaveText(["on the slow model"]);
  // The chat opened on the picked model, not the harness's default.
  await expect(page.locator(".composer-controls").getByTestId("model-picker")).toHaveAccessibleName("Model: Fake Slow");
});

test("the start screen's thinking level carries into the chat", async ({ page }) => {
  await signInAndOpen(page);
  // The level has its own chip beside the model's, as in a chat, and it names the harness's own default until one is picked.
  const start = page.locator(".start-screen");
  const chip = start.getByTestId("thinking-picker");
  const level = page.getByRole("slider", { name: "Thinking" });
  await expect(chip).toBeVisible();
  await expect(start.getByTestId("model-picker")).toHaveAccessibleName(/^Model: Fake Echo$/);
  // Walk the stops from the start to a word (the keyboard's Home, then one stop at a time).
  const stopAt = async (word: string) => {
    await level.focus();
    await level.press("Home");
    for (let i = 0; i < 8 && (await level.getAttribute("aria-valuetext")) !== word; i++) await level.press("ArrowRight");
    await expect(level).toHaveAttribute("aria-valuetext", word);
  };
  const pickModel = async (query: string, name: RegExp) => {
    await page.keyboard.press("Escape");
    await start.getByTestId("model-picker").click();
    const dialog = page.getByRole("dialog", { name: "Choose a model" });
    await expect(dialog.getByRole("slider")).toHaveCount(0);
    await dialog.getByRole("combobox", { name: "Search models" }).fill(query);
    await dialog.getByRole("option", { name }).click();
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
  };
  await chip.click();
  await expect(level).toHaveAttribute("aria-valuetext", "Model default");
  await stopAt("High");
  await expect(chip).toHaveAccessibleName("Thinking: high");
  // The chip offers the chosen model's own levels, and a model that does not take the picked one drops it,
  // rather than starting a chat the harness refuses.
  await pickModel("gpt-5.5", /^GPT-5\.5\b(?! Mini)/);
  await chip.click();
  await stopAt("Extra high");
  await expect(chip).toContainText("Extra high");
  await pickModel("glm", /GLM-5\.3-Flash/);
  await expect(chip).toContainText("Default");
  await chip.click();
  await expect(level).toHaveAttribute("aria-valuetext", "Model default");
  await level.focus();
  await level.press("End");
  await expect(level).not.toHaveAttribute("aria-valuetext", "Extra high");
  await stopAt("High");
  await expect(chip).toHaveAccessibleName("Thinking: high");
  await page.keyboard.press("Escape");
  await page.getByRole("textbox", { name: box }).fill("think hard");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("user-prompt")).toHaveText(["think hard"]);
  // The chat opened on the picked thinking level.
  await expect(page.locator(".composer-controls").getByTestId("thinking-picker")).toHaveAccessibleName(/high/);
});

test("a double Enter (or double click) makes exactly one chat", async ({ page }) => {
  await signInAndOpen(page);
  const words = `only once ${Date.now()}`;
  const input = page.getByRole("textbox", { name: box });
  await input.fill(words);
  await input.press("Enter");
  await input.press("Enter");
  await expect(page.getByTestId("user-prompt")).toHaveText([words]);
  await expect(tabs(page)).toHaveCount(1);
  await showSidebar(page);
  await expect(page.locator(".session", { hasText: words })).toHaveCount(1);
});

test("an Enter on the held start screen does not send its words again", async ({ page }) => {
  await signInAndOpen(page);
  let creates = 0;
  page.on("request", (r) => void (r.method() === "POST" && new URL(r.url()).pathname === "/api/chats" && creates++));
  // Without its events the chat has no first prompt to draw, so the start screen stays held.
  await page.route(/\/api\/chats\/[^/]+\/events/, () => undefined);
  const input = page.getByRole("textbox", { name: box });
  await input.fill("held once");
  await input.press("Enter");
  const held = page.locator(".start-screen[inert] textarea");
  await expect(held).toHaveValue("held once");
  await held.dispatchEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
  await expect(page.locator(".start-screen[inert]")).toHaveCount(0);
  expect(creates).toBe(1);
});

test("the agent chip and the sidebar's harness row pick the same thing", async ({ page }) => {
  await signInAndOpen(page, "beta");
  const chip = page.getByRole("button", { name: "Agent for this chat" });
  const row = page.getByRole("complementary", { name: "Sessions" }).getByRole("button", { name: /^Harness: / });
  await showSidebar(page);
  // The chip switches the harness; the sidebar's row follows.
  await chip.click();
  await page.getByRole("listbox", { name: "Agent" }).getByRole("option", { name: "Fake B" }).click();
  await expect(row).toContainText("Fake B");
  await expect(page.getByRole("heading", { name: /What should Fake B do in beta\?/ })).toBeVisible();
  // And the other way round.
  await row.click();
  await page.getByRole("listbox", { name: "Harness" }).getByRole("option", { name: "Fake", exact: true }).click();
  await expect(chip).toContainText("Fake");
  await expect(page.getByRole("heading", { name: /What should Fake do in beta\?/ })).toBeVisible();
});

test("the folder chip switches between recent folders without the dialog", async ({ page }) => {
  await signInAndOpen(page);
  await signInAndOpen(page, "beta");
  const chip = folderChip(page);
  await expect(chip).toContainText("beta");
  await chip.click();
  const menu = page.getByRole("menu", { name: "Folder" });
  await expect(menu).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: /alpha/ })).toBeVisible();
  await menu.getByRole("menuitem", { name: /alpha/ }).click();
  await expect(menu).toBeHidden();
  await expect(chip).toContainText("alpha");
  await expect(page.getByRole("heading", { name: /What should Fake do in alpha\?/ })).toBeVisible();
  // The browser still opens from the chip's last entry.
  await chip.click();
  await menu.getByRole("menuitem", { name: "Choose another folder…" }).click();
  await expect(page.getByRole("dialog", { name: "Choose a project folder" })).toBeVisible();
});

test("New chat opens the folder picker over the start screen, and the picked folder lands in the box", async ({ page }) => {
  await signInAndOpen(page);
  await sendAndWait(page, "first chat");
  await showSidebar(page);
  await page.getByRole("button", { name: "New chat", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Choose a project folder" });
  await expect(dialog).toBeVisible();
  // Escape keeps the folder the start screen already had.
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("heading", { name: /What should Fake do in alpha\?/ })).toBeVisible();
  // Picking another folder switches the start screen to it, with the cursor in the box.
  await showSidebar(page);
  await page.getByRole("button", { name: "New chat", exact: true }).click();
  // By path: what the Recent and Browse lists hold depends on what other tests opened on the shared server.
  await dialog.getByLabel("Or type a path").fill(`${process.env.AWUI_E2E_ROOT as string}/beta`);
  await dialog.getByRole("button", { name: "Open", exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("heading", { name: /What should Fake do in beta\?/ })).toBeVisible();
  await expect(page.getByRole("textbox", { name: box })).toBeFocused();
  // The first chat's tab is still open.
  await expect(tabs(page)).toHaveCount(1);
});

test("words typed on a new tab's start screen are still there when its tab is shown again", async ({ page }) => {
  await signInAndOpen(page);
  await sendAndWait(page, "a chat to switch back to");
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  const field = page.getByRole("textbox", { name: box });
  await expect(field).toBeVisible();
  await field.fill("words I have not sent");
  // Another tab, then back: the new tab's screen was gone while the chat showed, and its box must not come back empty.
  await page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab", { name: /a chat to switch back to/ }).click();
  await expect(page.getByTestId("user-prompt")).toHaveText(["a chat to switch back to"]);
  await expect(page.getByRole("heading", { name: /What should/ })).toHaveCount(0);
  // Its tab is named after them, so two unsent chats can be told apart.
  await page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab", { name: /^words I have not sent$/ }).click();
  await expect(page.getByRole("textbox", { name: box })).toHaveText("words I have not sent");
  // And a send from it still fills that same tab in.
  const before = await tabs(page).count();
  await page.getByRole("textbox", { name: box }).press("Enter");
  await expect(page.getByTestId("user-prompt")).toHaveText(["words I have not sent"]);
  await expect(tabs(page)).toHaveCount(before);
});

/** What a menu shows on each frame for `ms`: its box and the crop and offset still on it. */
const watchMenu = (page: Page, selector: string, ms: number) =>
  page.evaluate(
    ([sel, span]) =>
      new Promise<{ left: number; bottom: number; moved: number; cropped: number }[]>((done) => {
        const frames: { left: number; bottom: number; moved: number; cropped: number }[] = [];
        const t0 = performance.now();
        const tick = () => {
          const el = document.querySelector(sel as string);
          if (el) {
            const r = el.getBoundingClientRect();
            const style = getComputedStyle(el);
            const matrix = style.transform === "none" ? null : new DOMMatrixReadOnly(style.transform);
            const crop = /inset\((-?[\d.]+)px/.exec(style.clipPath);
            frames.push({ left: r.left, bottom: r.bottom, moved: matrix ? Math.abs(matrix.m41) + Math.abs(matrix.m42) : 0, cropped: crop ? Math.max(0, Number(crop[1])) : 0 });
          }
          if (performance.now() - t0 < (span as number)) requestAnimationFrame(tick);
          else done(frames);
        };
        tick();
      }),
    [selector, ms] as const,
  );

test("the agent, model, permission and folder menus open above their chips on one left edge", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  const card = page.locator(".composer-card");
  const chips = [
    ["Agent for this chat", ".harness-menu:not(.permission-menu)"],
    ["Model", ".model-pop"],
    ["Thinking", ".effort-pop"],
    ["Permissions: Ask first", ".permission-menu"],
    ["Folder: alpha", ".folder-menu"],
  ] as const;
  for (const [name, menu] of chips) {
    const chip = name === "Model" ? card.getByTestId("model-picker") : card.getByRole("button", { name: new RegExp(`^${name}`) });
    await chip.click();
    const pop = page.locator(menu);
    await expect(pop).toBeVisible();
    // Let the open settle, then compare the boxes: the menu's left edge is the chip's less 4px, and it ends above the chip.
    await expect.poll(async () => (await pop.evaluate((el) => (el as HTMLElement).dataset.morph !== undefined ? getComputedStyle(el).transform : "none"))).toBe("none");
    const [c, m] = [(await chip.boundingBox())!, (await pop.boundingBox())!];
    expect(Math.abs(m.x - (c.x - 4)), name).toBeLessThanOrEqual(1.5);
    expect(m.y + m.height, name).toBeLessThanOrEqual(c.y);
    await page.keyboard.press("Escape");
    await expect(pop).toHaveCount(0);
  }
});

test("a composer menu drifts back toward its chip as it closes, and the next one comes out of the one it replaces", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  const card = page.locator(".composer-card");
  await card.getByTestId("model-picker").click();
  await expect(page.locator(".model-pop")).toBeVisible();
  await page.waitForTimeout(300);
  // Closing is not only a fade: some frame shows the panel offset toward its chip (its text never cropped).
  const leaving = watchMenu(page, ".model-pop", 400);
  await page.keyboard.press("Escape");
  const closing = await leaving;
  expect(Math.max(...closing.map((f) => f.cropped + f.moved))).toBeGreaterThan(4);

  // Choosing another chip while one is open: the new menu's first frame is where the old one stood, and it arrives at its own place.
  await card.getByTestId("model-picker").click();
  await expect(page.locator(".model-pop")).toBeVisible();
  await page.waitForTimeout(300);
  const arriving = watchMenu(page, ".permission-menu:not(.is-leaving)", 450);
  await card.getByRole("button", { name: /^Permissions/ }).click();
  const frames = await arriving;
  expect(frames.length).toBeGreaterThan(2);
  // Its own place is where it stands once nothing moves it, however long the machine takes to get there.
  const menu = page.locator(".permission-menu:not(.is-leaving)");
  await expect.poll(() => menu.evaluate((el) => el.getAnimations().length)).toBe(0);
  const [at, chip] = [(await menu.boundingBox())!, (await card.getByRole("button", { name: /^Permissions/ }).boundingBox())!];
  expect(Math.abs(frames[0]!.left - at.x)).toBeGreaterThan(20);
  expect(Math.abs(at.x - (chip.x - 4))).toBeLessThanOrEqual(1.5);
  await expect(page.locator(".model-pop")).toHaveCount(0);
});

test("the start screen offers the harness's permission modes, and the pick is where the new chat starts", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  const chip = page.locator(".composer-card").getByRole("button", { name: /^Permissions: Ask first/ });
  await expect(chip).toBeVisible();
  await chip.click();
  await page.getByRole("option", { name: "Accept edits" }).click();
  await expect(page.locator(".composer-card").getByRole("button", { name: /^Permissions: Accept edits/ })).toBeVisible();
  await page.getByRole("textbox", { name: box }).fill("start in accept edits");
  await page.getByRole("textbox", { name: box }).press("Enter");
  await expect(page.getByTestId("user-prompt")).toHaveText(["start in accept edits"]);
  await expect(page.getByTestId("permission-picker")).toHaveAttribute("data-mode", "acceptEdits");
});

test("a new tab's start screen starts with an empty box, not the words typed on the screen before it", async ({ page }) => {
  await signInAndOpen(page);
  await sendAndWait(page, "a chat to keep");
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await page.getByRole("textbox", { name: box }).fill("words for the first draft");
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await expect(tabs(page)).toHaveCount(3);
  await expect(page.getByRole("textbox", { name: box })).toHaveValue("");
  // The first draft still has its words.
  await tabs(page).nth(1).click();
  await expect(page.getByRole("textbox", { name: box })).toHaveValue("words for the first draft");
});


test("the new tab's composer takes the dock's box through its shared spring", async ({ page }) => {
  await signInAndOpen(page);
  await sendAndWait(page, "a chat to keep while composing a new tab");
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  const flight = await page.waitForFunction(() => {
    const run = document.getAnimations().find((animation) => animation.id === "morph:start-card");
    return run ? { id: run.id, easing: run.effect?.getComputedTiming().easing ?? "" } : null;
  });
  const timing = await flight.jsonValue();
  expect(timing).not.toBeNull();
  expect((timing as { easing: string }).easing).toMatch(/^linear\(/);
  await expect(page.locator(".start-screen .composer-card.is-landing")).toHaveCount(0, { timeout: 5000 });
});


test("the composer travels once between tabs: it takes off where it stood and never drops back after landing", async ({ page }) => {
  await signInAndOpen(page);
  await sendAndWait(page, "a chat to switch away from and back to");
  // Every frame's box of the one card on screen, from before the press until well after the spring is over.
  const travel = async (press: () => Promise<void>) => {
    await page.waitForTimeout(700);
    await page.evaluate(() => {
      const w = window as unknown as { tops: number[]; watching: boolean; glided: boolean };
      w.tops = [];
      w.watching = true;
      w.glided = false;
      const look = () => {
        const card = document.querySelector(".composer-card");
        if (card) w.tops.push(card.getBoundingClientRect().top);
        if (card?.getAnimations().some((run) => run.id === "morph:start-card")) w.glided = true;
        if (w.watching) requestAnimationFrame(look);
      };
      look();
    });
    await press();
    await page.waitForTimeout(1200);
    const { tops, glided } = await page.evaluate(() => {
      const w = window as unknown as { tops: number[]; watching: boolean; glided: boolean };
      w.watching = false;
      return { tops: w.tops, glided: w.glided };
    });
    const [from, to] = [tops[0]!, tops.at(-1)!];
    const way = Math.sign(to - from);
    expect(Math.abs(to - from), "the card changes places").toBeGreaterThan(60);
    // A busy machine may draw only the first and last frames of the spring, so the move itself counts too.
    expect(glided || tops.some((top) => Math.abs(top - from) > 3 && Math.abs(top - to) > 40), "it is seen on the way").toBe(true);
    const passed = tops.findIndex((top) => (top - to) * way >= 0);
    for (const top of tops.slice(0, passed)) expect((top - from) * way, "it leaves from where it stood").toBeGreaterThan(-3);
    // The spring's one overshoot is a few pixels; the bug threw the card more than a hundred back out.
    for (const top of tops.slice(passed)) expect(Math.abs(top - to), `landed once: ${tops.map(Math.round).join(" ")}`).toBeLessThan(20);
  };
  await travel(() => page.getByRole("button", { name: "New chat in a new tab" }).click());
  const count = await tabs(page).count();
  await travel(() => tabs(page).nth(count - 2).click());
  await travel(() => tabs(page).nth(count - 1).click());
  await travel(() => page.getByRole("tablist", { name: "Open tabs" }).getByRole("button", { name: /^Close / }).last().click());
});

/** The composer's card stands still at its size: two frames for a resize to reach it, then no spring running on it. */
async function quietCard(page: Page): Promise<void> {
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await expect(page.locator(".chat-body .composer-card.is-morphing")).toHaveCount(0);
}

test("the settled composer and its controls spring after a window resize", async ({ page }) => {
  await signInAndOpen(page);
  await sendAndWait(page, "a settled chat to resize");
  await page.setViewportSize({ width: 1360, height: 860 });
  // A resize during a spring still running starts none of its own, so the first one ends before the second.
  await quietCard(page);
  // Held as it starts: on a busy machine the whole spring can run before the page is asked about it.
  await page.evaluate(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (frames, options) {
      const run = animate.call(this, frames, options);
      if (run.id === "use-morph:resize") {
        run.pause();
        run.currentTime = 180;
      }
      return run;
    };
  });
  await page.setViewportSize({ width: 900, height: 820 });
  await expect.poll(() => page.locator(".chat-body .composer-card").evaluate((card) => card.getAnimations().map((run) => run.id))).toContain("use-morph:resize");
  await endFlight(page);
  await page.evaluate(() => {
    for (const run of document.getAnimations()) if (run.id.startsWith("use-morph:")) run.play();
  });
  await expect(page.locator(".chat-body .composer-card.is-morphing")).toHaveCount(0);
});


test("a draft line keeps the composer bottom still while its top springs", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0);
  const input = page.locator(".chat-body").getByRole("textbox", { name: "Message", exact: true });
  await input.fill("first line");
  await page.waitForTimeout(500);
  const growth = page.evaluate(async () => {
    const editor = document.querySelector(".chat-body .composer-input") as HTMLElement;
    const card = document.querySelector(".composer-card") as HTMLElement;
    const frames: { bottom:number; height:number; duration:number | undefined }[] = [];
    editor.dispatchEvent(new KeyboardEvent("keydown", { key:"Enter", shiftKey:true, bubbles:true }));
    for (let i=0;i<25;i++) {
      await new Promise(requestAnimationFrame);
      const rect = card.getBoundingClientRect();
      frames.push({ bottom:rect.bottom, height:rect.height, duration:card.getAnimations().find(a=>a.id==="use-morph:resize")?.effect?.getTiming().duration as number | undefined });
    }
    return frames;
  });
  const frames = await growth;
  expect(Math.max(...frames.map(f=>f.height))).toBeGreaterThan(frames.at(-1)!.height);
  expect(Math.max(...frames.map(f=>f.bottom)) - Math.min(...frames.map(f=>f.bottom))).toBeLessThan(0.1);
  expect(frames.some(f=>f.duration===380)).toBe(true);
});

test("a removed line leaves on the quick curve, and both reduced-motion settings are instant", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0);
  const input = page.locator(".chat-body").getByRole("textbox", { name: "Message", exact: true });
  await input.fill("first line\nsecond line");
  await expect.poll(() => input.evaluate((el) => (el as unknown as { value:string }).value)).toBe("first line\nsecond line");
  await input.press("ControlOrMeta+A");
  const shrinking = page.evaluate(async () => {
    const card = document.querySelector(".composer-card") as HTMLElement;
    const editor = document.querySelector(".chat-body .composer-input") as HTMLElement;
    editor.focus();
    editor.dispatchEvent(new KeyboardEvent("keydown", { key:"Backspace", bubbles:true }));
    const frames: { bottom:number; duration: number | undefined }[] = [];
    for (let i=0;i<18;i++) {
      await new Promise(requestAnimationFrame);
      frames.push({ bottom:card.getBoundingClientRect().bottom, duration:card.getAnimations().find(a=>a.id==="use-morph:resize")?.effect?.getComputedTiming().duration as number | undefined });
    }
    return frames;
  });
  await input.press("Backspace");
  const frames = await shrinking;
  expect(frames.some((f) => f.duration === 120)).toBe(true);
  expect(Math.max(...frames.map((f) => f.bottom)) - Math.min(...frames.map((f) => f.bottom))).toBeLessThan(0.1);

  await page.emulateMedia({ reducedMotion: "reduce" });
  const before = await page.locator(".composer-card").evaluate((el) => el.getBoundingClientRect().height);
  await input.press("Shift+Enter");
  expect(await page.locator(".composer-card").evaluate((el) => el.getAnimations().filter((a) => a.id === "use-morph:resize").length)).toBe(0);
  await expect.poll(() => page.locator(".composer-card").evaluate((el) => el.getBoundingClientRect().height)).toBeGreaterThan(before);

  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.evaluate(() => { localStorage.setItem("awui.liquidEffects", "false"); document.documentElement.removeAttribute("data-fluid-effects"); });
  await input.press("Shift+Enter");
  expect(await page.locator(".composer-card").evaluate((el) => el.getAnimations().filter((a) => a.id === "use-morph:resize").length)).toBe(0);
});

test("reduced motion places a resized composer without an animation", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signInAndOpen(page);
  await sendAndWait(page, "a quiet resize");
  await page.setViewportSize({ width: 880, height: 820 });
  expect(await page.locator(".chat-body .composer-card").evaluate((el) => el.getAnimations().filter((run) => run.id.startsWith("use-morph:")).length)).toBe(0);
  await expect(page.locator(".chat-body .composer-card.is-morphing")).toHaveCount(0);
});

test("a project's + opens its start screen in a new tab, without replacing the shown history", async ({ page }) => {
  // The per-folder + and the focus mode it is reached through are the grouped view's.
  await useProjectsView(page);
  await signInAndOpen(page);
  await sendAndWait(page, "a chat in alpha");
  await signInAndOpen(page, "beta");
  await sendAndWait(page, "a chat in beta");
  const before = await tabs(page).count();
  await showSidebar(page);
  // The list is focused on beta; alpha's + is in All projects, the focus head's switch menu's first item.
  await page.getByTestId("focused-project").locator(".focus-switch").click();
  await page.getByRole("menuitem", { name: "All projects" }).click();
  await page.getByRole("button", { name: "New chat in alpha" }).click();
  await expect(page.getByRole("heading", { name: /What should Fake do in alpha\?/ })).toBeVisible();
  await expect(page.getByTestId("user-prompt")).toHaveCount(0);
  await expect(tabs(page)).toHaveCount(before + 1);
  await expect(page.getByRole("textbox", { name: box })).toBeFocused();
  await page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab", { name: /a chat in beta/ }).click();
  await expect(page.getByTestId("user-prompt")).toHaveText(["a chat in beta"]);
  await page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab", { name: /^New chat$/ }).click();
  await expect(page.getByRole("heading", { name: /What should Fake do in alpha\?/ })).toBeVisible();
  await sendAndWait(page, "second chat in alpha");
  await expect(page.getByTestId("user-prompt")).toHaveText(["second chat in alpha"]);
});

test("the project's name in the header starts a chat there in a new tab, and the chat being read stays", async ({ page }) => {
  await signInAndOpen(page);
  await sendAndWait(page, "the chat I am reading");
  const before = await tabs(page).count();
  await page.getByRole("button", { name: "New chat in alpha" }).first().click();
  await expect(page.getByRole("heading", { name: /What should Fake do in alpha\?/ })).toBeVisible();
  await expect(tabs(page)).toHaveCount(before + 1);
  await expect(page.getByRole("textbox", { name: box })).toBeFocused();
  // The chat it was started from is still one tab away, untouched.
  await page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab", { name: /the chat I am reading/ }).click();
  await expect(page.getByTestId("user-prompt")).toHaveText(["the chat I am reading"]);
});

test.describe("shared into awui", () => {
  // The share target is the service worker's (playwright.config.ts blocks it elsewhere).
  test.use({ serviceWorkers: "allow" });

  test("a share's text and image wait in the start screen's box and go with the first message", async ({ page }) => {
    await signInAndOpen(page);
    await page.keyboard.press("Escape");
    await page.evaluate(async () => {
      await navigator.serviceWorker.ready;
    });
    await page.reload();
    await page.evaluate(() => navigator.serviceWorker.controller !== null || new Promise((r) => navigator.serviceWorker.addEventListener("controllerchange", () => r(true))));
    const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGP4z8AARAwQCgAf7gP9i18U1AAAAABJRU5ErkJggg==";
    const status = await page.evaluate(async (b64) => {
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
      const form = new FormData();
      form.append("text", "look at this screenshot");
      form.append("images", new File([bytes], "shot.png", { type: "image/png" }));
      const res = await fetch("/share", { method: "POST", body: form, redirect: "manual" });
      return res.type === "opaqueredirect" ? 303 : res.status;
    }, png);
    expect(status).toBe(303);
    await page.goto("/?share=1");
    await expect(page.getByRole("textbox", { name: box })).toHaveValue("look at this screenshot");
    await expect(page.getByRole("list", { name: "Attached images" }).getByRole("listitem")).toHaveCount(1);
    // Nothing exists until the send; then the image goes with the message.
    await expect(page.getByTestId("user-prompt")).toHaveCount(0);
    await send(page, "describe it");
    await expect(page.getByTestId("user-prompt")).toHaveText(["describe it"]);
  });
});

test("an image pasted or dropped on the start screen's box waits there and goes with the first message", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGP4z8AARAwQCgAf7gP9i18U1AAAAABJRU5ErkJggg==";
  const thumbnails = page.getByRole("list", { name: "Attached images" });
  const attached = thumbnails.getByRole("listitem");
  // As the browser sends a pasted screenshot: a file on the clipboard and no text.
  await page.evaluate((b64) => {
    const data = new DataTransfer();
    data.items.add(new File([Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))], "pasted.png", { type: "image/png" }));
    document.querySelector('textarea[aria-label="Message"]')?.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, png);
  await expect(attached).toHaveCount(1);
  // And one dropped on the card.
  await page.evaluate((b64) => {
    const data = new DataTransfer();
    data.items.add(new File([Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))], "dropped.png", { type: "image/png" }));
    const card = document.querySelector(".start-screen .composer-card") as HTMLElement;
    for (const type of ["dragover", "drop"]) card.dispatchEvent(new DragEvent(type, { dataTransfer: data, bubbles: true, cancelable: true }));
  }, png);
  await expect(attached).toHaveCount(2);
  // Poll the real boxes until the finite spring settles; the focus beam loops indefinitely.
  const textbox = page.getByRole("textbox", { name: "Message" });
  const sendButton = page.getByRole("button", { name: "Send", exact: true });
  await expect.poll(async () => {
    const thumbnailBox = (await thumbnails.boundingBox())!;
    const textBox = (await textbox.boundingBox())!;
    const sendBox = (await sendButton.boundingBox())!;
    return thumbnailBox.y + thumbnailBox.height <= textBox.y && textBox.y + textBox.height <= sendBox.y;
  }).toBe(true);
  const thumbnailBox = (await thumbnails.boundingBox())!;
  const cardBox = (await page.locator(".start-screen .composer-card").boundingBox())!;
  expect(thumbnailBox.x - cardBox.x).toBe(14);
  expect(cardBox.x + cardBox.width - (thumbnailBox.x + thumbnailBox.width)).toBe(14);
  await expect(page.getByRole("button", { name: "Attach images" })).toBeEnabled();
  // Nothing exists until the send; then both images go with the message.
  await expect(page.getByTestId("user-prompt")).toHaveCount(0);
  await send(page, "what do these show");
  await expect(page.getByTestId("user-prompt")).toHaveText(["what do these show"]);
  await expect(page.getByRole("img", { name: /image #2/i })).toBeVisible();
});

test("at full chat width the start screen's box keeps a gutter from the sidebar and the pane's edge", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  // What Settings → Chat width → Full sets.
  await page.evaluate(() => document.documentElement.style.setProperty("--chat-col", "100%"));
  const pane = (await page.locator(".start-screen").boundingBox())!;
  const card = (await page.locator(".start-screen .composer-card").boundingBox())!;
  expect(card.x - pane.x).toBeGreaterThanOrEqual(12);
  expect(pane.x + pane.width - (card.x + card.width)).toBeGreaterThanOrEqual(12);
});

test("the start screen fits a phone: chips wrap, and sending works at 360 px", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 740 });
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  const hero = page.locator(".start-screen");
  await expect(hero).toBeVisible();
  // Nothing scrolls sideways.
  const scroll = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(scroll).toBeLessThanOrEqual(0);
  // The chips row wraps inside the card instead of overflowing it.
  const row = page.locator(".start-screen .composer-bar");
  const card = page.locator(".start-screen .composer-card");
  expect((await row.boundingBox())!.width).toBeLessThanOrEqual((await card.boundingBox())!.width);
  await page.getByRole("textbox", { name: box }).fill("hello from a phone");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByTestId("user-prompt")).toHaveText(["hello from a phone"]);
  await expect(page.getByTestId("answer").last()).toContainText("Echo: hello from a phone");
});

test("sending from the start screen swaps it for the conversation at once, with no empty hero between", async ({ page }) => {
  await signInAndOpen(page);
  await expect(page.getByRole("heading", { name: /What should Fake do in alpha\?/ })).toBeVisible();
  // Watch every DOM change from here: the chat's own hero (an empty chat's heading and box) must never be drawn, and the
  // start screen must be gone in the same commit that draws the first prompt.
  await page.evaluate(() => {
    const seen = { emptyHero: false, bothAtOnce: false, boxes: 0 };
    (window as unknown as { __swap: typeof seen }).__swap = seen;
    new MutationObserver(() => {
      if (document.querySelector(".hero:not(.start-screen)")) seen.emptyHero = true;
      if (document.querySelector(".start-screen") && document.querySelector('[data-testid="user-prompt"]')) seen.bothAtOnce = true;
      seen.boxes = Math.max(seen.boxes, document.querySelectorAll('textarea[aria-label="Message"]:not([inert] *)').length);
    }).observe(document.body, { subtree: true, childList: true, attributes: true });
  });
  const input = page.getByRole("textbox", { name: box });
  await input.fill("no flash please");
  await input.press("Enter");
  await expect(page.getByTestId("user-prompt")).toHaveText(["no flash please"]);
  await expect(page.locator(".start-screen")).toHaveCount(0);
  await expect(page.getByTestId("answer").last()).toContainText("Echo: no flash please");
  const seen = await page.evaluate(() => (window as unknown as { __swap: { emptyHero: boolean; bothAtOnce: boolean; boxes: number } }).__swap);
  expect(seen.emptyHero).toBe(false);
  expect(seen.bothAtOnce).toBe(false);
  // While the start screen is held it is inert, so there is never a second live "Message" box beside the chat's.
  expect(seen.boxes).toBeLessThanOrEqual(1);
});

// What a send from the start screen animates (morph.ts): the box glides down to the dock, the words lift into the first
// prompt. Sampled by animation id on every frame from the Enter, since both are over in half a second.
const flightsAfterSend = async (page: import("@playwright/test").Page, text: string): Promise<string[]> => {
  await page.evaluate(() => {
    const ids = new Set<string>();
    (window as unknown as { __flights: Set<string> }).__flights = ids;
    const tick = () => {
      for (const a of document.getAnimations()) if (a.id.startsWith("morph:")) ids.add(a.id);
      requestAnimationFrame(tick);
    };
    tick();
  });
  const input = page.getByRole("textbox", { name: box });
  await input.fill(text);
  await input.press("Enter");
  await expect(page.getByTestId("answer").last()).toContainText(`Echo: ${text}`);
  await page.waitForTimeout(700);
  return page.evaluate(() => [...(window as unknown as { __flights: Set<string> }).__flights].sort());
};

test("the start screen's box glides to the dock and its words lift into the first prompt", async ({ page }) => {
  await signInAndOpen(page);
  expect(await flightsAfterSend(page, "glide me")).toEqual(["morph:start-card", "morph:start-prompt"]);
  // Nothing is left clipped or mid-flight once it has landed.
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0);
  await expect(page.locator(".bubble.is-lifting")).toHaveCount(0);
});

test("with reduced motion the swap is still one step, and nothing glides", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signInAndOpen(page);
  expect(await flightsAfterSend(page, "hold still")).toEqual([]);
  await expect(page.getByTestId("user-prompt")).toHaveText(["hold still"]);
});

/**
 * The dock's flight, found and held: the page-side helpers below take it out of the live rAF stream, so every
 * assertion reads a frame the test chose rather than whichever one a busy main thread managed to draw.
 */
const waitForFlight = (page: import("@playwright/test").Page) =>
  page.waitForFunction(() => document.getAnimations().some((run) => run.id === "morph:start-card"), undefined, { timeout: 10_000 });

/**
 * Hold the flight at `share` of its time (0 is its first frame, 1 its last) and report the dock's painted box.
 * A page still settling under it makes the watch retarget, which replaces the animation: the hold is re-applied to
 * whatever run is live until the run stops changing, so the frame measured is a frame that has come to rest.
 */
const holdFlight = (page: import("@playwright/test").Page, share: number) =>
  page.evaluate(async (at) => {
    let held: Animation | null = null;
    let stable = 0;
    for (let pass = 0; pass < 40 && stable < 3; pass++) {
      const run = document.getAnimations().find((animation) => animation.id === "morph:start-card") ?? null;
      stable = run !== null && run === held ? stable + 1 : 0;
      held = run;
      if (run) {
        run.pause();
        const duration = run.effect?.getComputedTiming().duration;
        run.currentTime = (typeof duration === "number" ? duration : 380) * at;
      }
      await new Promise((resolve) => requestAnimationFrame(resolve));
    }
    const card = document.querySelector(".chat-body .composer-card") as HTMLElement;
    const rect = card.getBoundingClientRect();
    const recorded = card.dataset.landingTakeoff;
    return {
      top: rect.top,
      bottom: rect.bottom,
      left: rect.left,
      width: rect.width,
      height: rect.height,
      transform: getComputedStyle(card).transform,
      stillFlying: card.classList.contains("is-landing"),
      /** How many times the base moved under the flight and it was re-flown. */
      retargets: Number(card.dataset.landingRetargets ?? "0"),
      /** The box this flight's first frame is drawn in: the handoff's, or a retarget's compensated one. */
      from: recorded ? (JSON.parse(recorded) as { top: number; left: number; width: number; height: number }) : null,
      /** The box the start screen handed over, as the dock recorded it when it claimed the handoff. */
      handed: card.dataset.landingFrom ? (JSON.parse(card.dataset.landingFrom) as { top: number; left: number; width: number; height: number }) : null,
    };
  }, share);

/** End the flight (and any retarget it has made), then wait for the card to be at rest with no watch left. */
const endFlight = async (page: import("@playwright/test").Page) => {
  // Released rather than finished: the flight ends the way it does for a reader who does not pause it, which is
  // also the path that stops its watch.
  await releaseMotion(page, "morph:start-card");
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0, { timeout: 5000 });
  await expect(page.locator(".composer-card[data-landing-watch]")).toHaveCount(0);
};

/**
 * Send by pressing Enter from inside the page, so the box the screen hands over is read in the same tick. The dock's
 * flight, and every retarget of it, starts paused: `endFlight` lets it go.
 */
const sendFromBox = async (page: import("@playwright/test").Page) => {
  await holdMotion(page, "morph:start-card");
  return page.evaluate(() => {
    const card = document.querySelector(".start-screen .composer-card") as HTMLElement;
    const field = document.querySelector(".start-screen textarea") as HTMLTextAreaElement;
    const rect = card.getBoundingClientRect();
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    return { top: rect.top, left: rect.left, width: rect.width, height: rect.height };
  });
};

test("the dock flies from the start screen's box to its own place", async ({ page }) => {
  await signInAndOpen(page);
  await page.getByRole("textbox", { name: box }).fill("carry this down\nand on, over a second line\nand a third for good measure");
  await sendFromBox(page);
  await waitForFlight(page);
  // The box the start screen handed over, recorded on the card by the dock that claimed it: the box is re-taken
  // when the held screen unmounts, so the one read at Enter is not necessarily this one. The draft runs to three lines, so the
  // start card stands taller than the dock it becomes and a take-off pinned on the wrong edge would show.
  const first = await holdFlight(page, 0);
  expect(first.handed, "the dock records the box it was handed").not.toBeNull();
  // The first frame is that box, both edges of it: the height it carries is the box's, and it rests on the box's
  // bottom edge — the card is pinned to the bottom of its column, so its own height animation grows the top
  // upward, and the bottom is the edge that does not move.
  expect(Math.abs(first.height - first.handed!.height)).toBeLessThanOrEqual(2);
  expect(Math.abs(first.top - first.handed!.top)).toBeLessThanOrEqual(2);
  expect(Math.abs(first.bottom - (first.handed!.top + first.handed!.height))).toBeLessThanOrEqual(2);
  expect(first.stillFlying).toBe(true);
  // A translate, not a fade: the first frame is moved off its own layout box by the flight.
  expect(/matrix\(1, 0, 0, 1, [-\d.]+, [-\d.]+\)/.test(first.transform)).toBe(true);
  // Half way through its time, it is strictly between the two places: the flight is a move, not a fade.
  const mid = await holdFlight(page, 0.5);
  const rest = await holdFlight(page, 1);
  expect(mid.top).toBeGreaterThan(first.top + 1);
  const settledBox = await page.locator(".chat-body .composer-card").evaluate((el) => el.getBoundingClientRect().top);
  expect(Math.abs(settledBox - rest.top), "a small spring overshoot is allowed before settling near the real dock").toBeLessThanOrEqual(40);
  // Finished, it rests on its own layout box with no transform left, and nothing is still watching it.
  await endFlight(page);
  const settled = await page.locator(".chat-body .composer-card").evaluate((el) => {
    const rect = el.getBoundingClientRect();
    return { top: rect.top, height: rect.height, transform: getComputedStyle(el).transform };
  });
  expect(settled.transform).toBe("none");
  expect(Math.abs(settled.top - rest.top)).toBeLessThanOrEqual(2);
  expect(settled.top).toBeGreaterThan(first.handed!.top + 8);
});

test("a base shift under the flight is retargeted, not stepped", async ({ page }) => {
  await signInAndOpen(page);
  await page.getByRole("textbox", { name: box }).fill("push the dock up");
  await sendFromBox(page);
  await waitForFlight(page);
  // Held at a fifth of its time, where the height morph still has most of its distance to close: no time passes
  // on its own, so the only thing that can move it is the base under it — and a take-off pinned on the wrong
  // edge would show by the height still in flight.
  const before = await holdFlight(page, 0.2);
  // 30 px of extra padding on the composer moves the card's own box: the base the flight is a transform against.
  await page.evaluate(() => {
    const composer = document.querySelector(".chat-body > .composer") as HTMLElement;
    composer.style.paddingBottom = "30px";
  });
  // The watch retargeted: hold the new flight at its first frame, which is where it takes off.
  await expect(page.locator(".chat-body .composer-card")).toHaveAttribute("data-landing-retargets", "1");
  const retake = await holdFlight(page, 0);
  expect(retake.retargets).toBeGreaterThanOrEqual(1);
  // The new flight takes off where the eye last saw the card, on both edges: the mid-flight height the old
  // flight still carried is part of the take-off, so the 30 px the base moved never reaches the screen — and
  // neither does the height difference a top-pinned take-off would sit above it by.
  expect(retake.from).not.toBeNull();
  expect(Math.abs(retake.from!.top - before.top)).toBeLessThanOrEqual(2);
  expect(Math.abs((retake.from!.top + retake.from!.height) - (before.top + before.height))).toBeLessThanOrEqual(2);
  // ... and the frame it is painted in is that take-off, not the shifted box.
  expect(Math.abs(retake.top - before.top)).toBeLessThanOrEqual(2);
  expect(Math.abs(retake.bottom - before.bottom)).toBeLessThanOrEqual(2);
  await endFlight(page);
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0);
});


test("a window resize retargets the composer's shared spring instead of cancelling it", async ({ page }) => {
  await signInAndOpen(page);
  await page.getByRole("textbox", { name: box }).fill("keep the dock moving as the window changes");
  await sendFromBox(page);
  await waitForFlight(page);
  await holdFlight(page, 0.25);
  await page.setViewportSize({ width: 1040, height: 820 });
  await expect(page.locator(".chat-body .composer-card.is-landing")).toHaveCount(1);
  await expect(page.locator(".chat-body .composer-card")).toHaveAttribute("data-landing-retargets", /[1-9]/);
  const retarget = await holdFlight(page, 0);
  expect(retarget.retargets).toBeGreaterThanOrEqual(1);
  await endFlight(page);
  const actualWidth = await page.locator(".chat-body .composer-card").evaluate((el) => el.getBoundingClientRect().width);
  expect(actualWidth).toBeLessThanOrEqual(retarget.width + 1);
  expect(actualWidth).toBeGreaterThan(600);
});

test("the field is the reader's from the first frame: focus and typing survive the glide", async ({ page }) => {
  await signInAndOpen(page);
  const input = page.getByRole("textbox", { name: box });
  await input.fill("first words");
  await input.press("Enter");
  // The dock's box has focus at once, while the card is still flying; what is typed now stays.
  const dock = page.getByRole("textbox", { name: box });
  await expect(dock).toBeFocused();
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(1);
  await page.keyboard.type("typed mid-flight");
  await expect(dock).toHaveText(/typed mid-flight/);
  // The words that were sent are the transcript's; the field holds only what came after them.
  await expect(page.getByTestId("user-prompt")).toHaveCount(1);
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0, { timeout: 5000 });
  expect((await dock.textContent()) ?? "").toContain("typed mid-flight");
  await expect(page.locator(".composer-card[data-landing-watch]")).toHaveCount(0);
});

test("a run that streams from the first frame leaves the landed dock where it is", async ({ page }) => {
  await signInAndOpen(page);
  const input = page.getByRole("textbox", { name: box });
  await input.fill("slow stream please");
  await sendFromBox(page);
  await waitForFlight(page);
  await endFlight(page);
  // Landed, it stays put while the run streams into the transcript above it.
  const at = await page.locator(".chat-body .composer-card").evaluate((el) => el.getBoundingClientRect().top);
  await page.waitForTimeout(700);
  expect(Math.abs((await page.locator(".chat-body .composer-card").evaluate((el) => el.getBoundingClientRect().top)) - at)).toBeLessThanOrEqual(1);
});

test("reduced motion and Simple bars place the dock at once", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signInAndOpen(page);
  await page.getByRole("textbox", { name: box }).fill("no glide please");
  await sendFromBox(page);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0);
  await expect(page.locator(".composer-card[data-landing-watch]")).toHaveCount(0);

  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.addInitScript(() => window.localStorage.setItem("awui.liquidEffects", "false"));
  await page.reload();
  await signInAndOpen(page);
  await page.getByRole("textbox", { name: box }).fill("simple bars please");
  await sendFromBox(page);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0);
});

test("a phone places the dock at once", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await signInAndOpen(page);
  await page.getByRole("textbox", { name: box }).fill("phone send");
  await sendFromBox(page);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0);
});

test("a send the server refuses leaves the start screen and its draft as they were", async ({ page }) => {
  await page.route("**/api/chats", (route) => (route.request().method() === "POST" ? route.fulfill({ status: 500, json: { error: "nope" } }) : route.continue()));
  await signInAndOpen(page);
  const input = page.getByRole("textbox", { name: box });
  await input.fill("this one fails");
  await sendFromBox(page);
  // The screen stays up, the words stay in its box, and nothing left a handoff behind for a later mount.
  await expect(page.locator(".start-screen")).toBeVisible();
  await expect(page.getByRole("textbox", { name: box })).toHaveText(/this one fails/);
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0);
  await expect(page.getByTestId("user-prompt")).toHaveCount(0);
});
