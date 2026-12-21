// GRO-56 Phase 4: the menus' two materials — frosted while the page is still, solid with no blur while a run
// streams, a session works or anything scrolls — the composer card's backing layer (which is what lets a menu
// frost the transcript at all), and the direction a list unclips in.
import { expect, test, type Page } from "@playwright/test";
import { openChat, signInAndOpen } from "./helpers.js";
import { isolatedTest } from "./isolated-fixture.js";

/** Every menu the phase gives a face: the command menu, the composer's pickers, and every list menu. */
const MENUS = ".command-menu, .model-pop, .harness-menu, .permission-menu, .usage-pop, .menu-list";

/** The command menu, open over the transcript: "/" at the head of the draft is the whole gesture. */
async function openCommandMenu(page: Page) {
  await page.getByRole("textbox", { name: "Message" }).fill("/");
  await expect(page.locator(".command-menu")).toBeVisible();
}

const frost = (page: Page, selector: string) => page.locator(selector).first().evaluate((el) => getComputedStyle(el).backdropFilter);

// A run in any session makes the backdrop live, including sessions another spec leaves running.
isolatedTest("a settled menu frosts, and every menu goes solid the moment the page is live", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await openCommandMenu(page);
  // Settled (fluid effects, no run, nothing scrolling): the dock's face behind the shared 12px blur. Typing
  // scrolls the composer into view, so the live attribute may still be up for its settle time; poll through it.
  await expect.poll(() => frost(page, ".command-menu"), { timeout: 10_000 }).toContain("blur(12px)");

  // Live: the attribute backdrop-live.ts owns, set and read in one task so no settle timer can clear it first.
  const live = await page.evaluate((menus) => {
    document.documentElement.setAttribute("data-backdrop-live", "");
    const found = [...document.querySelectorAll(menus)].map((el) => getComputedStyle(el).backdropFilter);
    document.documentElement.removeAttribute("data-backdrop-live");
    return found;
  }, MENUS);
  expect(live.length).toBeGreaterThan(0);
  expect(live.every((value) => value === "none")).toBe(true);
});

test("simple effects keep the solid face and add no blur", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await openCommandMenu(page);
  const simple = await page.evaluate((menus) => {
    document.documentElement.removeAttribute("data-fluid-effects");
    const found = [...document.querySelectorAll(menus)].map((el) => getComputedStyle(el).backdropFilter);
    document.documentElement.setAttribute("data-fluid-effects", "");
    return found;
  }, MENUS);
  expect(simple.length).toBeGreaterThan(0);
  expect(simple.every((value) => value === "none")).toBe(true);
});

test("no ancestor of the command menu or the model picker is a backdrop root", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const roots = async (selector: string) =>
    page.locator(selector).first().evaluate((el) => {
      const found: string[] = [];
      for (let node = el.parentElement; node !== null; node = node.parentElement) {
        const cs = getComputedStyle(node);
        const why: string[] = [];
        if (cs.filter !== "none") why.push(`filter: ${cs.filter}`);
        if (Number(cs.opacity) < 1) why.push(`opacity: ${cs.opacity}`);
        if (cs.maskImage !== "none") why.push(`mask-image: ${cs.maskImage}`);
        if (cs.clipPath !== "none") why.push(`clip-path: ${cs.clipPath}`);
        if (cs.backdropFilter !== "none") why.push(`backdrop-filter: ${cs.backdropFilter}`);
        if (cs.mixBlendMode !== "normal") why.push(`mix-blend-mode: ${cs.mixBlendMode}`);
        if (cs.willChange !== "auto") why.push(`will-change: ${cs.willChange}`);
        if (why.length > 0) found.push(`${node.tagName.toLowerCase()}${node.getAttribute("class") ? `.${node.getAttribute("class")!.trim().replace(/\s+/g, ".")}` : ""}: ${why.join(", ")}`);
      }
      return found;
    });

  await openCommandMenu(page);
  expect(await roots(".command-menu")).toEqual([]);
  await page.keyboard.press("Escape");
  await page.getByTestId("model-picker").click();
  await expect(page.locator(".model-pop").first()).toBeVisible();
  expect(await roots(".model-pop")).toEqual([]);
});

test("a menu grows from its trigger on the shared spring and leaves on the hover duration", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await openCommandMenu(page);
  const motion = await page.locator(".command-menu").evaluate((el) => {
    const cs = getComputedStyle(el);
    const root = getComputedStyle(document.documentElement);
    return {
      name: cs.animationName,
      timing: cs.animationTimingFunction,
      duration: cs.animationDuration,
      spring: root.getPropertyValue("--spring").trim(),
      springDuration: root.getPropertyValue("--dur-spring").trim(),
      leaveDuration: root.getPropertyValue("--dur-hover").trim(),
    };
  });
  // Up from the composer's edge, on the app's one spring: the same numeric stops, not a plain ease.
  expect(motion.name).toBe("pop-up");
  // As numbers: a token written ".38s" is read back from the animation as "0.38s".
  expect(parseFloat(motion.duration)).toBe(parseFloat(motion.springDuration));
  // The values only: Chromium writes the computed list back with its implied "0%" stop and leading zeros.
  const stops = (value: string) => (value.match(/-?\d*\.?\d+%?/g) ?? []).filter((n) => !n.endsWith("%")).map(Number).join(",");
  expect(motion.timing).toContain("linear(");
  expect(stops(motion.timing)).toBe(stops(motion.spring));
  // Closing is the quick eased furl, never the spring, and it is gone well inside the spring's own 0.38s.
  expect(parseFloat(motion.leaveDuration)).not.toBe(parseFloat(motion.springDuration));
  await page.keyboard.press("Escape");
  await expect(page.locator(".command-menu")).toHaveCount(0, { timeout: 300 });
});

test.describe("reduced motion", () => {
  test.use({ reducedMotion: "reduce" });

  test("menus are in place at once", async ({ page }) => {
    await signInAndOpen(page);
    await openChat(page);
    await openCommandMenu(page);
    expect(await page.locator(".command-menu").evaluate((el) => getComputedStyle(el).animationName)).toBe("none");
  });
});

test("reduced transparency makes every menu solid", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await openCommandMenu(page);
  // Chrome-only emulation, through CDP: the media feature has no page.emulateMedia form yet.
  const client = await page.context().newCDPSession(page);
  await client.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-transparency", value: "reduce" }] });
  const solid = await page.evaluate((menus) => {
    const alpha = (value: string) => {
      const numbers = value.match(/[\d.]+/g)?.map(Number) ?? [];
      return numbers.length >= 4 ? numbers[3]! : 1;
    };
    return [...document.querySelectorAll(menus)].map((el) => ({ frost: getComputedStyle(el).backdropFilter, alpha: alpha(getComputedStyle(el).backgroundColor) }));
  }, MENUS);
  expect(solid.length).toBeGreaterThan(0);
  for (const face of solid) {
    expect(face.frost).toBe("none");
    expect(face.alpha).toBeGreaterThanOrEqual(0.98);
  }
});
