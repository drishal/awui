// The start screen: the main pane with no chat — one question, a box, and the
// agent and folder chips. Nothing spawns until a send.
import { expect, test } from "@playwright/test";
import { newChat, send, sendAndWait, showSidebar, signInAndOpen, useProjectsView } from "./helpers.js";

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
  await expect(picker).toHaveAccessibleName("Model: Fake Echo · Low");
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
  // The model chip's footer offers the harness's thinking levels before any chat exists, as the effort slider whose
  // first stop is the model's own default.
  await page.locator(".start-screen").getByTestId("model-picker").click();
  const dialog = page.getByRole("dialog", { name: "Choose a model" });
  const thinking = dialog.getByRole("group", { name: "Thinking level" });
  const level = thinking.getByRole("slider", { name: "Thinking" });
  await expect(level).toBeVisible();
  await expect(level).toHaveAttribute("aria-valuetext", "Model default");
  // Walk the stops from the start to a word (the keyboard's Home, then one stop at a time).
  const stopAt = async (word: string) => {
    await level.focus();
    await level.press("Home");
    for (let i = 0; i < 8 && (await level.getAttribute("aria-valuetext")) !== word; i++) await level.press("ArrowRight");
    await expect(level).toHaveAttribute("aria-valuetext", word);
  };
  await stopAt("High");
  // The chip says the level picked here, not the harness's default one (it settles a moment after the last key).
  await expect(page.locator(".start-screen").getByTestId("model-picker")).toHaveAccessibleName("Model: Fake Echo · High");
  // The footer offers the chosen model's own levels, and a model that does not take the picked one drops it,
  // rather than starting a chat the harness refuses.
  await dialog.getByRole("combobox", { name: "Search models" }).fill("gpt-5.5");
  await dialog.getByRole("option", { name: /^GPT-5\.5\b(?! Mini)/ }).click();
  await stopAt("Extra high");
  // A step settles a moment after the last key; wait for it to land before switching models, or the switch comes first.
  await expect(page.locator(".start-screen").getByTestId("model-picker")).toHaveAccessibleName(/Extra high/);
  await dialog.getByRole("combobox", { name: "Search models" }).fill("glm");
  await dialog.getByRole("option", { name: /GLM-5\.3-Flash/ }).click();
  // The other model has no such stop: its slider is a new one, back on "Model default".
  await expect(level).toHaveAttribute("aria-valuetext", "Model default");
  await level.focus();
  await level.press("End");
  await expect(level).not.toHaveAttribute("aria-valuetext", "Extra high");
  await stopAt("High");
  await page.keyboard.press("Escape");
  await page.getByRole("textbox", { name: box }).fill("think hard");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("user-prompt")).toHaveText(["think hard"]);
  // The chat opened on the picked thinking level.
  await expect(page.locator(".composer-controls").getByTestId("thinking-picker")).toHaveAccessibleName(/high/);
});

test("a double Enter (or double click) makes exactly one chat", async ({ page }) => {
  await signInAndOpen(page);
  const input = page.getByRole("textbox", { name: box });
  await input.fill("only once");
  await input.press("Enter");
  await input.press("Enter");
  await expect(page.getByTestId("user-prompt")).toHaveText(["only once"]);
  await expect(tabs(page)).toHaveCount(1);
  await showSidebar(page);
  await expect(page.locator(".session", { hasText: "only once" })).toHaveCount(1);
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
  await page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab", { name: /Fake New chat/ }).click();
  await expect(page.getByRole("heading", { name: /What should Fake do in alpha\?/ })).toBeVisible();
  await sendAndWait(page, "second chat in alpha");
  await expect(page.getByTestId("user-prompt")).toHaveText(["second chat in alpha"]);
});

test("a share's text and image wait in the start screen's box and go with the first message", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
  });
  await page.reload();
  await page.evaluate(() => navigator.serviceWorker.controller !== null || new Promise((r) => navigator.serviceWorker.addEventListener("controllerchange", () => r(true))));
  const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP4z8DAwMDAxMDAwMDAAAANHQEDasKb6QAAAABJRU5ErkJggg==";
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

test("an image pasted or dropped on the start screen's box waits there and goes with the first message", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP4z8DAwMDAxMDAwMDAAAANHQEDasKb6QAAAABJRU5ErkJggg==";
  const attached = page.getByRole("list", { name: "Attached images" }).getByRole("listitem");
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

/** One frame of the swap: the composer card's painted box, whether it is flying, and whether the start screen is up. */
interface FlightFrame {
  t: number;
  top: number | null;
  height: number | null;
  transform: string;
  landing: boolean;
  start: boolean;
}

/**
 * Sample the composer card every frame, without waiting: the caller starts a send while this runs, then awaits.
 * The card is the start screen's before the swap and the chat's after it, and `landing` says which phase it is in.
 */
const sampleFlight = (page: import("@playwright/test").Page, frames = 120) =>
  page.evaluate((n) => new Promise<FlightFrame[]>((resolve) => {
    const out: FlightFrame[] = [];
    const tick = () => {
      const card = document.querySelector(".composer-card") as HTMLElement | null;
      const rect = card?.getBoundingClientRect();
      out.push({
        t: performance.now(),
        top: rect ? rect.top : null,
        height: rect ? rect.height : null,
        transform: card ? getComputedStyle(card).transform : "",
        landing: card ? card.classList.contains("is-landing") : false,
        start: document.querySelector(".start-screen") !== null,
      });
      if (out.length >= n) resolve(out);
      else requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }), frames);

test("the dock flies from the start screen's card to its own place", async ({ page }) => {
  await signInAndOpen(page);
  const input = page.getByRole("textbox", { name: box });
  await input.fill("carry this down");
  // Measured after the draft grew the box: the card is taller than the empty one, and this is where it sends from.
  const from = await page.locator(".start-screen .composer-card").boundingBox();
  expect(from).not.toBeNull();
  const flight = sampleFlight(page);
  await input.press("Enter");
  const frames = await flight;

  const flying = frames.filter((f) => f.landing && f.top !== null && f.height !== null);
  expect(flying.length).toBeGreaterThan(3);
  // The dock's landing is the box the held screen left, taken with its press give out (measure.ts): the first
  // flying frame is already there, not a few pixels inside it. The held screen's card drifts as the hero leaves,
  // so the place to compare with is the last frame before the swap — which is the box the screen handed over.
  const held = frames.filter((f) => f.start && !f.landing && f.top !== null).pop();
  expect(held).toBeDefined();
  // One frame of the settle around the swap is missed when a frame runs long (the tab strip and the held screen are
  // both moving then), so a dropped frame's drift is allowed; a handoff that was not used starts at the dock's own box,
  // hundreds of pixels away.
  const gap = flying[0]!.t - held!.t;
  expect(gap).toBeLessThan(90);
  expect(Math.abs(flying[0]!.top! - held!.top!)).toBeLessThanOrEqual(gap > 24 ? 30 : 3);
  expect(Math.abs(flying[0]!.height! - held!.height!)).toBeLessThanOrEqual(3);
  // ... and it is close to where the box was drawn before the send, so the flight starts where the reader saw it
  // (the page settles a little around a new chat: a tab appears, the held screen's bar loses its Send).
  expect(Math.abs(held!.top! - from!.y)).toBeLessThanOrEqual(80);
  // Its own rest is further down the page; at about half way the card is between the two, and never behind.
  const resting = frames.filter((f) => !f.landing && !f.start && f.top !== null && f.transform === "none");
  expect(resting.length).toBeGreaterThan(3);
  const rest = resting[resting.length - 1]!.top!;
  expect(rest).toBeGreaterThan(from!.y + 8);
  const mid = flying[Math.floor(flying.length / 2)]!;
  expect(mid.top!).toBeGreaterThan(from!.y + 2);
  expect(mid.top!).toBeLessThan(rest - 2);
  // At rest the card is on its own layout box: no transform left over from the flight.
  expect(resting[resting.length - 1]!.transform).toBe("none");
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
  await page.waitForTimeout(700);
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0);
  expect((await dock.textContent()) ?? "").toContain("typed mid-flight");
});

test("a run that streams from the first frame does not move the dock while it lands", async ({ page }) => {
  await signInAndOpen(page);
  const input = page.getByRole("textbox", { name: box });
  await input.fill("slow stream please");
  const flight = sampleFlight(page, 150);
  await input.press("Enter");
  const frames = await flight;
  const flying = frames.filter((f) => f.landing && f.top !== null);
  expect(flying.length).toBeGreaterThan(3);
  // One move, downward, with no jump: a layout that shifted under the glide would show as a step far larger than
  // the flight's own frames, or as a reversal. The ease-out is quickest at the start, so the cap is a share of the
  // distance travelled, not a pixel count.
  const travel = Math.abs(flying[flying.length - 1]!.top! - flying[0]!.top!);
  for (let at = 1; at < flying.length; at++) {
    const step = flying[at]!.top! - flying[at - 1]!.top!;
    expect(step).toBeGreaterThanOrEqual(-1);
    expect(step).toBeLessThanOrEqual(Math.max(40, travel * 0.45));
  }
  // Landed, it stays put for the rest of the run: the stream would otherwise drag it frame by frame.
  const settled = frames.filter((f) => !f.landing && !f.start && f.top !== null);
  const tops = settled.map((f) => f.top!);
  expect(Math.max(...tops) - Math.min(...tops)).toBeLessThanOrEqual(1);
});

test("reduced motion and Simple bars place the dock at once", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signInAndOpen(page);
  const input = page.getByRole("textbox", { name: box });
  await input.fill("no glide please");
  const reduced = sampleFlight(page, 60);
  await input.press("Enter");
  expect((await reduced).some((f) => f.landing)).toBe(false);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });

  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.addInitScript(() => window.localStorage.setItem("awui.liquidEffects", "false"));
  await page.reload();
  await signInAndOpen(page);
  const again = page.getByRole("textbox", { name: box });
  await again.fill("simple bars please");
  const simple = sampleFlight(page, 60);
  await again.press("Enter");
  expect((await simple).some((f) => f.landing)).toBe(false);
});

test("a phone places the dock at once", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await signInAndOpen(page);
  const input = page.getByRole("textbox", { name: box });
  await input.fill("phone send");
  const flight = sampleFlight(page, 60);
  await input.press("Enter");
  expect((await flight).some((f) => f.landing)).toBe(false);
});

test("a send the server refuses leaves the start screen and its draft as they were", async ({ page }) => {
  await page.route("**/api/chats", (route) => (route.request().method() === "POST" ? route.fulfill({ status: 500, json: { error: "nope" } }) : route.continue()));
  await signInAndOpen(page);
  const input = page.getByRole("textbox", { name: box });
  await input.fill("this one fails");
  const flight = sampleFlight(page, 60);
  await input.press("Enter");
  const frames = await flight;
  // The screen stays up, the words stay in its box, and nothing left a handoff behind for a later mount.
  await expect(page.locator(".start-screen")).toBeVisible();
  await expect(page.getByRole("textbox", { name: box })).toHaveText(/this one fails/);
  expect(frames.some((f) => f.landing)).toBe(false);
  await expect(page.getByTestId("user-prompt")).toHaveCount(0);
});
