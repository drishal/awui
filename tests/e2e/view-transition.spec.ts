// Whole-surface swaps: the one guard that starts a view transition, what it is allowed to photograph, and the
// squircle chrome that is only an enhancement. Measured in the real browser, since both are platform features.
import { expect, test, type Page } from "@playwright/test";
import { openChat, send, showSidebar, signInAndOpen } from "./helpers.js";

type VtWindow = { __vtPanes: string[]; __vtShots: string[][] };

const paneNames = (page: Page) => page.evaluate(() => (window as unknown as VtWindow).__vtPanes.slice());
const clearPaneNames = (page: Page) => page.evaluate(() => {
  (window as unknown as VtWindow).__vtPanes.length = 0;
  (window as unknown as VtWindow).__vtShots.length = 0;
});
/** What each transition photographed: the view-transition pseudo-elements animating once it was ready. */
const shots = (page: Page) => page.evaluate(() => (window as unknown as VtWindow).__vtShots.slice());

/** Record the detail pane's `view-transition-name` at the moment a transition starts, so a test can tell both
 *  whether one started and what it was allowed to photograph. */
const spyOnViewTransitions = async (page: Page) => {
  await page.addInitScript(() => {
    const names: string[] = [];
    const photographed: string[][] = [];
    Object.defineProperty(window, "__vtPanes", { value: names, configurable: true });
    Object.defineProperty(window, "__vtShots", { value: photographed, configurable: true });
    const record = (t: ViewTransition) => {
      void t.ready.then(() => {
        const pseudo = document.getAnimations().map((a) => (a.effect instanceof KeyframeEffect ? a.effect.pseudoElement : null));
        photographed.push(pseudo.filter((p): p is string => Boolean(p?.startsWith("::view-transition"))));
      }, () => photographed.push([]));
      return t;
    };
    const wrap = () => {
      const start = document.startViewTransition;
      if (typeof start !== "function") return;
      document.startViewTransition = function (this: Document, update: () => void | Promise<void>) {
        const pane = document.querySelector(".settings-pane");
        names.push(pane instanceof HTMLElement ? getComputedStyle(pane).viewTransitionName : "");
        // A test can hold the update back (window.__vtHold), so it reads the pane while the swap is still running.
        const held = (window as unknown as { __vtHold?: { promise: Promise<void> } }).__vtHold;
        if (held) return record(start.call(this, async () => { await held.promise; await update(); }));
        return record(start.call(this, update));
      } as typeof document.startViewTransition;
    };
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", wrap, { once: true });
    else wrap();
  });
};

test("squircle corners reach the chrome, and only there", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const squircle = await page.evaluate(() => CSS.supports("corner-shape", "squircle"));

  await showSidebar(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Settings", exact: true });
  await expect(dialog).toBeVisible();
  const corner = await dialog.evaluate((el) => ({ shape: getComputedStyle(el).getPropertyValue("corner-shape").trim(), radius: getComputedStyle(el).borderRadius }));
  // The test browser (Chromium) draws it; a round corner is reported as superellipse(1), a squircle as a flatter one.
  if (squircle) {
    expect(corner.shape).not.toBe("superellipse(1)");
    expect(corner.radius).toBe("18px");
  } else {
    expect(corner.shape).toBe("superellipse(1)");
    expect(corner.radius).toBe("14px");
  }

  // The composer's capsules are plain round at half their height, never a superellipse; a session row keeps its own plain radius.
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  const pill = await page.locator(".composer-pill").first().evaluate((el) => ({ shape: getComputedStyle(el).getPropertyValue("corner-shape").trim(), radius: getComputedStyle(el).borderRadius }));
  expect(pill.shape).toBe("superellipse(1)");
  expect(pill.radius).toBe("16px");
  // The pill's own sheen (motion.css's ::after) follows the same corner, or a pressed pill shows a round
  // sweep inside a squircle one.
  const trigger = page.locator(".pill-trigger").first();
  expect(await trigger.evaluate((el) => getComputedStyle(el, "::after").getPropertyValue("corner-shape").trim())).toBe(await trigger.evaluate((el) => getComputedStyle(el).getPropertyValue("corner-shape").trim()));
  // A pill joined to its neighbours keeps its own squared-off edge: the retune never rounds a split control.
  expect(await page.locator(".composer-pill-settings .pill-trigger").first().evaluate((el) => getComputedStyle(el).borderTopLeftRadius)).toBe("0px");
  const row = await page.locator(".session-sublist .session").first().evaluate((el) => getComputedStyle(el).getPropertyValue("corner-shape").trim());
  expect(row).toBe("superellipse(1)");

  // The quiet surface recipe (the context panel's tiles) is enhanced too.
  await page.getByTestId("context-ring").click();
  await page.getByTestId("usage-more").click();
  const tile = page.locator(".usage-tile.is-surface").first();
  await expect(tile).toBeVisible();
  expect(await tile.evaluate((el) => getComputedStyle(el).getPropertyValue("corner-shape").trim())).toBe(corner.shape);
  expect(await tile.evaluate((el) => getComputedStyle(el).borderRadius)).toBe(squircle ? "12px" : "10px");
});

test("a Settings section change swaps only its detail pane, guarded like every other surface", async ({ page }) => {
  await spyOnViewTransitions(page);
  await signInAndOpen(page);
  await openChat(page);

  const settings = page.getByRole("dialog", { name: "Settings", exact: true });
  /** Open Settings and change section, from a clean record of what the platform was asked for. */
  const openSection = async (name: string) => {
    await showSidebar(page);
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await expect(settings).toBeVisible();
    await clearPaneNames(page);
    await settings.getByRole("tab", { name, exact: true }).click();
  };

  // Motion on, nothing streaming: one transition, and the pane is the only thing it names.
  await openSection("Layout");
  await expect.poll(() => paneNames(page)).toEqual(["settings-detail"]);
  // Only the pane is photographed. A snapshot of the page itself would flatten the dialog's frosted backdrop,
  // and the chat behind it showed sharp for the length of the swap.
  await expect.poll(() => shots(page)).toHaveLength(1);
  const [photo = []] = await shots(page);
  expect(photo.some((p) => p.includes("(settings-detail)"))).toBe(true);
  expect(photo.filter((p) => p.includes("(root)"))).toEqual([]);
  // The name is the swap's, not the pane's: it leaves with the transition.
  await expect.poll(() => page.locator(".settings-pane").evaluate((el) => getComputedStyle(el).viewTransitionName)).toBe("none");
  await page.keyboard.press("Escape");
  await expect(settings).toBeHidden();

  // Reduced motion: the plain cut, and no name left behind.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await openSection("Tool cards");
  expect(await paneNames(page)).toEqual([]);
  expect(await page.locator(".settings-pane").evaluate((el) => getComputedStyle(el).viewTransitionName)).toBe("none");
  await page.keyboard.press("Escape");
  await page.emulateMedia({ reducedMotion: "no-preference" });

  // A run streaming behind the dialog: a transcript must never be photographed, so neither the section
  // change nor the route into Settings starts one.
  await send(page, "slow and long");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await openSection("Agents");
  expect(await paneNames(page)).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
});

test("fast steps down the Settings rail leave no name on the pane", async ({ page }) => {
  await spyOnViewTransitions(page);
  await signInAndOpen(page);
  await showSidebar(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings", exact: true });
  await expect(settings).toBeVisible();
  await settings.getByRole("tab", { name: "Appearance", exact: true }).click();
  await expect.poll(() => page.locator(".settings-pane").evaluate((el) => getComputedStyle(el).viewTransitionName)).toBe("none");
  // Two steps inside 50 ms: the second swap skips the first, and each asks for the pane's name. The second is
  // held before it commits, so the pane is read while its swap is still running.
  await clearPaneNames(page);
  const hold = await page.evaluate(() => {
    const w = window as unknown as { __vtHold: { promise: Promise<void>; resolve: () => void } | null };
    let release = () => {};
    const promise = new Promise<void>((resolve) => { release = resolve; });
    w.__vtHold = { promise, resolve: () => release() };
    return true;
  });
  expect(hold).toBe(true);
  await settings.getByRole("tab", { name: "Appearance", exact: true }).focus();
  await page.keyboard.press("ArrowDown");
  await page.waitForTimeout(40);
  await page.keyboard.press("ArrowDown");
  expect((await paneNames(page)).filter((name) => name === "settings-detail")).toHaveLength(2);
  // Still named while the held swap runs: the name belongs to the swap, and only its end clears it.
  expect(await page.locator(".settings-pane").evaluate((el) => getComputedStyle(el).viewTransitionName)).toBe("settings-detail");
  await page.evaluate(() => {
    const w = window as unknown as { __vtHold: { resolve: () => void } | null };
    w.__vtHold?.resolve();
    w.__vtHold = null;
  });
  // Released, the held swap commits and clears the name it set.
  await expect.poll(() => page.locator(".settings-pane").evaluate((el) => getComputedStyle(el).viewTransitionName)).toBe("none");
});


test("a touch device gets the plain cut: no snapshot is taken there", async ({ browser, baseURL }) => {
  // The guard's handheld arm (morph.ts) is also a unit test; here a real coarse-pointer context is asked for
  // the same swap a wide screen takes, and must get the instant cut instead.
  const touch = await browser.newContext({ baseURL, hasTouch: true, viewport: { width: 1280, height: 800 } });
  const page = await touch.newPage();
  await spyOnViewTransitions(page);
  try {
    await page.goto("/");
    expect(await page.evaluate(() => window.matchMedia("(pointer: coarse)").matches)).toBe(true);
    // The palette, not the sidebar: this context never opened a chat, and the rail starts folded here.
    await page.keyboard.press("Control+k");
    await page.locator(".palette input").first().fill("Settings");
    await page.keyboard.press("Enter");
    const settings = page.getByRole("dialog", { name: "Settings", exact: true });
    await expect(settings).toBeVisible();
    await clearPaneNames(page);
    await settings.getByRole("tab", { name: "Layout", exact: true }).click();
    await expect(settings.locator('[data-settings-row="autocollapse"]')).toBeVisible();
    expect(await paneNames(page)).toEqual([]);
    expect(await page.locator(".settings-pane").evaluate((el) => getComputedStyle(el).viewTransitionName)).toBe("none");
  } finally {
    await touch.close();
  }
});
