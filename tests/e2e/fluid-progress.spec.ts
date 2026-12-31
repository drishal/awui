// Motion exposure: measure real native DOM/CSS, not a smoothened static mock.
import { expect, test } from "@playwright/test";
import { newChat, openChat, send, showSidebar, signInAndOpen } from "./helpers.js";

test("context and effort water are present then stop when reduced motion wins", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("model-picker").click();
  await page.getByRole("button", { name: "Compare models", exact: true }).click();
  await page.keyboard.press("Escape");
  await page.getByTestId("thinking-picker").click();
  await expect(page.getByRole("dialog", { name: "Thinking effort" })).toBeVisible();
  await expect(page.locator(".effort-wash")).toHaveCSS("animation-name", "effort-water-tide");
  await page.screenshot({ path: "/tmp/awui-effort-water-desktop.png"});
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.locator(".composer-config-chip").click();
  await expect(page.getByRole("dialog", { name: "Chat settings", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Thinking: low", exact: true }).click();
  await expect(page.locator(".effort-body")).toBeVisible();
  await page.locator(".effort-body").screenshot({ path: "/tmp/awui-effort-water-phone.png"});
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Close", exact: true }).click();
  await page.getByTestId("context-ring").click();
  const cap = page.getByTestId("context-capacity");
  // The chip's popover is a narrow meter: the plain bar with the one shared CSS edge, never a second SVG.
  await expect(cap.locator(".capacity-bar.fluid-fill")).toBeVisible();
  await expect(cap.locator(".capillary")).toHaveCount(0);
  expect(await cap.locator(".capacity-bar").evaluate(el => getComputedStyle(el, "::after").display)).not.toBe("none");
  await page.screenshot({ path: "/tmp/awui-context-liquid-desktop.png"});
  await page.getByTestId("usage-more").click();
  // The full view draws one bar: the segmented window meter, with the same shared edge at its used share.
  const meter = page.locator(".usage-details .usage-hero .usage-meter");
  await expect(meter).toHaveCount(1);
  await expect(meter).toHaveClass(/fluid-fill/);
  expect(await meter.evaluate(el => getComputedStyle(el, "::after").animationName)).toBe("fluid-meniscus");
  await page.locator(".usage-details .usage-hero").screenshot({ path: "/tmp/awui-context-liquid-full.png"});
  await page.getByRole("button", { name: "Close", exact: true }).first().click();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByTestId("context-ring").click();
  await expect(cap.locator(".capacity-bar.fluid-fill")).toBeVisible();
  await page.getByTestId("context-ring").focus();
  await expect(page.getByRole("dialog", { name: "Context and usage", exact: true })).toBeVisible();
  // The phone sheet is the same narrow bar: the CSS edge, and no SVG wash outside the full view.
  await expect(cap.locator(".capacity-bar.fluid-fill")).toBeVisible();
  await expect(cap.locator(".capillary")).toHaveCount(0);
  expect(await cap.locator(".capacity-bar").evaluate(el => getComputedStyle(el, "::after").display)).not.toBe("none");
  await expect(cap.getByRole("button", { name: "Simple bars", exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await showSidebar(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("dialog", { name: "Settings", exact: true }).getByRole("tab", { name: "Appearance", exact: true }).click();
  const motionRow = page.locator('[data-settings-row="motion"]');
  await motionRow.getByRole("button", { name: "Simple bars", exact: true }).click();
  await page.keyboard.press("Escape");
  // Simple bars: the shared edge is gone from the narrow bar, and its measured slices stay.
  await page.getByTestId("context-ring").click();
  expect(await cap.locator(".capacity-bar").evaluate(el => getComputedStyle(el, "::after").display)).toBe("none");
  await expect(cap.locator(".capacity-bar > span").first()).toBeVisible();
  await page.keyboard.press("Escape");
  expect(await page.locator(".capacity-switch").count()).toBe(0);
  expect(await page.evaluate(() => document.documentElement.hasAttribute("data-fluid-effects"))).toBe(false);
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.getByTestId("context-ring").click();
  await expect(page.getByTestId("context-capacity").locator(".capillary")).toHaveCount(0);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await showSidebar(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("dialog", { name: "Settings", exact: true }).getByRole("tab", { name: "Appearance", exact: true }).click();
  await motionRow.getByRole("button", { name: "Liquid", exact: true }).click();
  expect(await page.evaluate(() => document.documentElement.hasAttribute("data-fluid-effects"))).toBe(true);
});

test("the full view's one meter carries the window's real share, skin or no skin", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signInAndOpen(page);
  await openChat(page);
  // Under reduced motion the decoration is off; the meter still measures the real share of the window.
  await page.getByTestId("context-ring").click();
  await page.getByTestId("usage-more").click();
  const track = page.locator(".usage-details .usage-hero .usage-meter");
  await expect(track).toBeVisible();
  const share = await track.evaluate((el) => {
    const used = Array.from(el.querySelectorAll(".usage-meter-fill > span"), (slice) => slice.getBoundingClientRect().width).reduce((sum, w) => sum + w, 0);
    return used / el.getBoundingClientRect().width;
  });
  expect(share).toBeGreaterThan(0.06);
  expect(share).toBeLessThan(0.12);
  expect(await track.evaluate(el => getComputedStyle(el, "::after").display)).toBe("none");
});

test("the ring and the capacity bar read one palette, and the liquid edges obey the one switch", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const ring = page.getByTestId("context-ring");
  await ring.click();
  const bar = page.getByTestId("context-capacity").locator(".capacity-bar");
  await expect(bar).toBeVisible();
  // One class, one palette: the slices and the ring's arcs are the same colours in the same order.
  const slices = await bar.locator("span:not(.is-free)").evaluateAll(els => els.map(el => getComputedStyle(el).backgroundColor));
  const arcs = await ring.locator(".context-arc").evaluateAll(els => els.map(el => getComputedStyle(el).stroke));
  expect(slices.length).toBeGreaterThan(0);
  expect(arcs.slice(0, slices.length)).toEqual(slices);
  // Liquid on: the edge on the bar and the bead on the ring's arc are drawn.
  const meniscus = ring.locator(".context-meniscus");
  await expect(meniscus).toHaveCount(1);
  expect(await bar.evaluate(el => getComputedStyle(el, "::after").display)).not.toBe("none");
  expect(await meniscus.evaluate(el => getComputedStyle(el).display)).not.toBe("none");
  // The bead breathes only while the chat works, so a resting page draws nothing.
  const beadMoves = () => meniscus.evaluate(el => el.getAnimations().some(a => a.playState === "running"));
  expect(await beadMoves()).toBe(false);
  await page.keyboard.press("Escape");
  await send(page, "slow");
  await expect.poll(beadMoves).toBe(true);
  await expect.poll(beadMoves, { timeout: 15_000 }).toBe(false);
  // Simple bars: the decoration is gone, while the slices, the arc, and the numbers stay.
  const motionRow = page.locator('[data-settings-row="motion"]');
  const pickMotion = async (name: string) => {
    await showSidebar(page);
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await page.getByRole("dialog", { name: "Settings", exact: true }).getByRole("tab", { name: "Appearance", exact: true }).click();
    await motionRow.getByRole("button", { name, exact: true }).click();
    await page.keyboard.press("Escape");
  };
  await page.keyboard.press("Escape");
  await pickMotion("Simple bars");
  await ring.click();
  await expect(bar.locator("span").first()).toBeVisible();
  await expect(ring.locator(".context-arc").first()).toBeVisible();
  expect(await bar.evaluate(el => getComputedStyle(el, "::after").display)).toBe("none");
  expect(await meniscus.evaluate(el => getComputedStyle(el).display)).toBe("none");
  // Liquid back on, with reduced motion: the switch says yes, the decoration is still not drawn.
  await page.keyboard.press("Escape");
  await pickMotion("Liquid");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await ring.click();
  expect(await bar.evaluate(el => getComputedStyle(el, "::after").display)).toBe("none");
  expect(await meniscus.evaluate(el => getComputedStyle(el).display)).toBe("none");
});

test("narrow meters take the one shared fill class, and no meter draws an SVG", async ({ page }) => {
  await page.route("**/api/limits**", route => route.fulfill({
    json: {
      accounts: [{ id: "claude", source: "claude", provider: "anthropic", plan: "max", limited: false, at: Date.now(), windows: [{ label: "5 hours", used: 0.42, resetsAt: Date.now() + 3_600_000 }] }],
      errors: [],
    },
  }));
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "e2eprogress");
  const meter = page.getByTestId("test-meter").first();
  const fill = meter.locator(".test-meter-fill");
  await expect(fill).toHaveClass(/fluid-fill/);
  await expect(meter.locator("svg")).toHaveCount(0);
  expect(await fill.evaluate(el => getComputedStyle(el, "::after").display)).not.toBe("none");
  // The plan-limit bars take the same class, and no SVG of their own.
  await page.getByRole("button", { name: /^Usage/ }).click();
  const limits = page.getByRole("dialog", { name: "Usage" }).locator(".usage-limits");
  await expect(limits.locator(".limits-fill").first()).toHaveClass(/fluid-fill/);
  await expect(limits.locator("svg")).toHaveCount(0);
  // Let the run settle before the test ends, so its row is not left live for the next one.
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
});

test("the Context window card draws one segmented meter, with the shared fluid edge at the used share", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("context-ring").click();
  await page.getByTestId("usage-more").click();
  const hero = page.locator(".usage-details .usage-hero");
  await expect(hero).toBeVisible();
  // One horizontal track in the card, not the short duplicate the details hero used to draw above it.
  await expect(hero.locator(".capacity-bar, .usage-meter, .capillary")).toHaveCount(1);
  const meter = hero.locator(".usage-meter");
  await expect(meter).toHaveClass(/fluid-fill/);
  // It is the segmented track: the window's slices, and the 75 % / 90 % marks under it.
  expect(await meter.locator(".usage-meter-fill > span").count()).toBeGreaterThan(1);
  await expect(hero.locator(".usage-mark")).toHaveCount(2);
  // The shared edge is drawn and animated, and settles on the spring because the share it reads is the
  // registered number (the edge itself carries no transition, so it cannot arrive late).
  const edge = await meter.evaluate((el) => {
    const after = getComputedStyle(el, "::after");
    return { display: after.display, animation: after.animationName, property: getComputedStyle(el).transitionProperty, duration: getComputedStyle(el).transitionDuration, right: Number.parseFloat(after.right) };
  });
  expect(edge.display).not.toBe("none");
  expect(edge.animation).toBe("fluid-meniscus");
  expect(edge.property).toBe("--filled");
  expect(edge.duration).toBe("0.38s");
  // It ends at the used share, not at the track's end.
  const widths = await meter.evaluate((el) => ({
    track: el.getBoundingClientRect().width,
    filled: Array.from(el.querySelectorAll(".usage-meter-fill > span"), (slice) => slice.getBoundingClientRect().width).reduce((sum, w) => sum + w, 0),
  }));
  expect(Math.abs(edge.right - (widths.track - widths.filled))).toBeLessThan(3);
  // Filled / Free / Reported still say the figures, and bring no second bar with them.
  await expect(hero.getByText(/^Filled /)).toBeVisible();
  await expect(hero.getByText(/^Reported /)).toBeVisible();
  // Reduced motion removes the decoration; the slices, the marks, and the numbers stay.
  await page.emulateMedia({ reducedMotion: "reduce" });
  expect(await meter.evaluate(el => getComputedStyle(el, "::after").display)).toBe("none");
  expect(await meter.locator(".usage-meter-fill > span").first().evaluate(el => getComputedStyle(el).transitionDuration)).toBe("0s");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  // Simple bars removes it too, and the segmented meter stays with its numbers.
  await page.keyboard.press("Escape");
  await showSidebar(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("dialog", { name: "Settings", exact: true }).getByRole("tab", { name: "Appearance", exact: true }).click();
  await page.locator('[data-settings-row="motion"]').getByRole("button", { name: "Simple bars", exact: true }).click();
  await page.keyboard.press("Escape");
  await page.getByTestId("context-ring").click();
  await page.getByTestId("usage-more").click();
  const simple = page.locator(".usage-details .usage-hero .usage-meter");
  await expect(simple).toBeVisible();
  expect(await simple.evaluate(el => getComputedStyle(el, "::after").display)).toBe("none");
  expect(await simple.locator(".usage-meter-fill > span").count()).toBeGreaterThan(1);
  await expect(page.locator(".usage-details .usage-hero .usage-mark")).toHaveCount(2);
});

test("the fill share is one registered number: it eases, and it lands at once with motion off", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("context-ring").click();
  const bar = page.getByTestId("context-capacity").locator(".capacity-bar");
  await expect(bar).toBeVisible();

  // The share is a real <percentage>, so a change can be interpolated rather than snapped.
  expect(await bar.evaluate((el) => getComputedStyle(el).getPropertyValue("--filled").trim())).toMatch(/%$/);
  expect(await bar.evaluate((el) => getComputedStyle(el).transitionProperty)).toBe("--filled");
  const eased = await bar.evaluate(async (el) => {
    const before = parseFloat(getComputedStyle(el).getPropertyValue("--filled"));
    el.style.setProperty("--filled", "64%");
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    // Bounding the sample to actual effect time keeps CPU-starved compositor scheduling out of this check.
    const transition = el.getAnimations().find((run) => run instanceof CSSTransition && run.transitionProperty === "--filled");
    if (!transition) throw new Error("no interpolated --filled transition");
    const duration = Number(transition.effect?.getComputedTiming().duration);
    transition.currentTime = duration * 0.2;
    transition.pause();
    const mid = parseFloat(getComputedStyle(el).getPropertyValue("--filled"));
    transition.currentTime = duration;
    transition.play();
    await transition.finished;
    return { before, mid, after: parseFloat(getComputedStyle(el).getPropertyValue("--filled")) };
  });
  expect(eased.mid).toBeGreaterThan(eased.before);
  expect(eased.mid).toBeLessThan(64);
  expect(eased.after).toBeCloseTo(64, 1);
  // The wash and the crest read the same number: their edge is at the share, with no transition of their own.
  expect(await bar.evaluate((el) => getComputedStyle(el, "::after").transitionProperty)).not.toBe("right");

  // Reduced motion puts the new share in place at once.
  await page.emulateMedia({ reducedMotion: "reduce" });
  expect(await bar.evaluate((el) => getComputedStyle(el).transitionProperty)).toBe("none");
  await page.emulateMedia({ reducedMotion: "no-preference" });

  // So does Simple bars.
  await page.keyboard.press("Escape");
  await showSidebar(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("dialog", { name: "Settings", exact: true }).getByRole("tab", { name: "Appearance", exact: true }).click();
  await page.locator('[data-settings-row="motion"]').getByRole("button", { name: "Simple bars", exact: true }).click();
  await page.keyboard.press("Escape");
  await page.getByTestId("context-ring").click();
  await expect(bar).toBeVisible();
  expect(await bar.evaluate((el) => getComputedStyle(el).transitionProperty)).toBe("none");
});

test("only a number is registered, never a colour: a theme swap starts no transition", async ({ page }) => {
  await signInAndOpen(page);
  // Every @property rule in the cascade, through the media/supports blocks that hold some of them.
  const registered = await page.evaluate(() => {
    const out: Array<{ name: string; syntax: string }> = [];
    const walk = (rules: CSSRuleList) => {
      for (const rule of Array.from(rules)) {
        const any = rule as unknown as { name?: string; syntax?: string; cssRules?: CSSRuleList };
        if (typeof any.name === "string" && typeof any.syntax === "string") out.push({ name: any.name, syntax: any.syntax });
        else if (any.cssRules) walk(any.cssRules);
      }
    };
    for (const sheet of Array.from(document.styleSheets)) walk(sheet.cssRules);
    return out;
  });
  expect(registered.map((r) => r.name)).toContain("--filled");
  expect(registered.filter((r) => /color/i.test(r.syntax))).toEqual([]);
  // The page's own colours carry no transition, so a scheme swap cuts over at once.
  for (const token of ["--bg", "--accent", "--text"]) {
    expect(await page.evaluate((name) => getComputedStyle(document.documentElement).transitionProperty.includes(name), token)).toBe(false);
  }
});
