import { expect, type Page, test } from "@playwright/test";
import { newChat, send, sendAndWait, signInAndOpen, slowMotion } from "./helpers.js";

// The composer's row as one set of capsules: one height, one centre line, one label size, round ends, on the start
// screen and in a chat. AWUI_SCREENSHOTS=<dir> also writes the pictures a change to the row is reviewed by.
const shots = process.env.AWUI_SCREENSHOTS;

/** Every face the row draws: its capsules and buttons, measured. */
const row = (page: Page) =>
  page.locator(".composer-bar").first().evaluate((bar) => {
    const seen = (el: Element) => el.getClientRects().length > 0;
    const box = (el: Element) => {
      const [r, s] = [el.getBoundingClientRect(), getComputedStyle(el)];
      return { name: el.getAttribute("aria-label") ?? el.className, x: r.x, right: r.right, h: Math.round(r.height), mid: r.y + r.height / 2, radius: s.borderTopLeftRadius, fill: s.backgroundColor, ink: s.color };
    };
    const all = (selector: string) => [...bar.querySelectorAll(selector)].filter(seen);
    const labels = [...all(".harness-row-name"), ...all(".pill-label"), ...all(".folder-chip-name")].map((el) => { const s = getComputedStyle(el); return `${s.fontSize}/${s.fontWeight}/${s.color}`; });
    const b = bar.getBoundingClientRect();
    return {
      capsules: all(".composer-pill, .composer-policy .pill-trigger, button.folder-chip").map(box),
      segments: all(".composer-pill button").map(box),
      tools: all(".composer-attach, .composer-voice, .composer-stash").map(box),
      labels, bar: { right: b.right, h: Math.round(b.height), overflow: bar.scrollWidth - bar.clientWidth },
    };
  });

async function expectOneRow(page: Page, segments: number) {
  const r = await row(page);
  expect(r.segments.length).toBe(segments);
  expect(r.bar.h).toBe(40);
  expect(r.bar.overflow).toBeLessThanOrEqual(0);
  for (const c of r.capsules) expect({ name: c.name, h: c.h, radius: c.radius, fill: c.fill }).toEqual({ name: c.name, h: 32, radius: "16px", fill: r.capsules[0]!.fill });
  for (const t of r.tools) expect({ name: t.name, h: t.h, radius: t.radius, fill: t.fill }).toEqual({ name: t.name, h: 32, radius: "50%", fill: "rgba(0, 0, 0, 0)" });
  // One centre line, one label face, and 6px between neighbouring capsules.
  for (const c of [...r.capsules, ...r.segments, ...r.tools]) expect(Math.abs(c.mid - r.capsules[0]!.mid), c.name).toBeLessThanOrEqual(0.5);
  expect(new Set(r.labels).size, r.labels.join(" ")).toBe(1);
  for (let i = 1; i < r.capsules.length; i++) expect(Math.round(r.capsules[i]!.x - r.capsules[i - 1]!.right)).toBe(6);
  // The joined capsule is round outside and flat where its segments meet.
  expect(r.segments[0]!.radius).toBe("16px");
  for (const s of r.segments.slice(1)) expect(s.radius, s.name).toBe("0px");
}

const shot = async (page: Page, name: string) => { if (shots) { await page.mouse.move(2, 2); await page.waitForTimeout(500); await page.locator(".composer-card").first().screenshot({ path: `${shots}/row-${name}.png` }); } };

for (const scheme of ["dark", "light"] as const)
  test(`the composer row is one set of capsules (${scheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await signInAndOpen(page);
    await page.getByRole("button", { name: /^Theme: / }).click();
    await page.getByRole("menu", { name: "Theme" }).getByRole("menuitemradio", { name: scheme === "dark" ? "Dark" : "Light", exact: true }).click();
    // The suite's server serves a base16 scheme; the light run takes it off, for the app's own light palette.
    if (scheme === "light") await page.evaluate(() => { document.querySelectorAll("style, link[href*='theme.css']").forEach((e) => { if (!/assets/.test(e.getAttribute("href") ?? "")) e.remove(); }); document.documentElement.removeAttribute("style"); document.documentElement.removeAttribute("data-scheme"); document.documentElement.dataset.theme = "light"; });
    await newChat(page);
    await expect(page.locator(".start-screen").getByTestId("thinking-picker")).toBeVisible();
    await shot(page, `start-${scheme}`);
    await expectOneRow(page, 3);
    // Every segment's whole box is its target, and one under the pointer takes the same face as any other.
    const [model, effort, folder] = [page.getByTestId("model-picker"), page.getByTestId("thinking-picker"), page.getByRole("button", { name: "Folder: alpha" })];
    const faces: string[] = [];
    for (const chip of [model, effort, folder]) {
      const b = (await chip.boundingBox())!;
      await page.mouse.move(b.x + b.width / 2, b.y + 2);
      await expect.poll(() => chip.evaluate((el) => el.matches(":hover"))).toBe(true);
      await page.waitForTimeout(250);
      faces.push(await chip.evaluate((el) => `${getComputedStyle(el).backgroundColor} ${getComputedStyle(el).color}`));
    }
    expect(new Set(faces).size, faces.join(" | ")).toBe(1);

    await sendAndWait(page, `row ${scheme}`);
    await shot(page, `chat-${scheme}`);
    await expectOneRow(page, 3);
    // A run in progress: the accent capsule and its round caret stand together, well clear of Stop.
    await send(page, "slow words");
    await page.getByRole("textbox", { name: "Message" }).fill("next");
    const primary = page.locator(".running-send-primary");
    await expect(primary).toBeVisible();
    await shot(page, `running-${scheme}`);
    // Read together and once settled: the row arrives on a spring.
    await expect.poll(() => page.locator(".running-send-actions").evaluate((el) => {
      const [p, more, stop] = [".running-send-primary", ".then-more", ".is-stop"].map((s) => el.querySelector(s)!.getBoundingClientRect()) as [DOMRect, DOMRect, DOMRect];
      return { heights: [p.height, more.height], caret: more.width, gap: Math.round(more.x - p.right), stop: Math.round(stop.x - more.right) };
    })).toEqual({ heights: [32, 32], caret: 32, gap: 4, stop: 12 });
    await page.locator(".round-btn.is-stop").click();
  });

test("the row keeps its order and never spills as the window narrows, and a phone's one chip shows a cautious mode", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  for (const width of [900, 768, 700]) {
    await page.setViewportSize({ width, height: 800 });
    await page.waitForTimeout(250);
    await shot(page, `start-${width}`);
    expect((await row(page)).bar.overflow, `${width}px`).toBeLessThanOrEqual(0);
  }
  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 760 });
    await page.waitForTimeout(250);
    await shot(page, `start-${width}`);
    expect((await row(page)).bar.overflow, `${width}px`).toBeLessThanOrEqual(0);
  }
  await page.setViewportSize({ width: 1100, height: 800 });
  await sendAndWait(page, "narrowing");
  await page.getByTestId("permission-picker").click();
  await page.getByRole("option", { name: "Bypass" }).click();
  await expect(page.getByTestId("permission-picker")).toHaveClass(/is-caution/);
  await shot(page, "chat-caution");
  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 760 });
    await page.waitForTimeout(250);
    await shot(page, `chat-${width}`);
    // Said once: by the mode's own capsule, or by the one chip where that capsule has no room.
    await expect(page.locator(".config-caution, .permission-trigger.is-caution").filter({ visible: true })).toHaveCount(1);
    expect((await row(page)).bar.overflow, `${width}px`).toBeLessThanOrEqual(0);
  }
});

test("Send stays inside the card on every frame while the window narrows", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await slowMotion(page, 0.3); // a busy machine still draws widths between the two it rests at
  const narrow = async (from: number, to: number) => {
    await page.setViewportSize({ width: from, height: 760 });
    // Two frames on, the resize has started its glide. A card still landing from the start screen (`morph:`) rests too: it takes no glide until it has.
    const resting = () => page.locator(".composer-card").first().evaluate(async (card) => {
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      return card.getAnimations({ subtree: true }).every((run) => !/^(use-)?morph:/.test(run.id));
    });
    await expect.poll(resting).toBe(true);
    await page.evaluate(() => {
      const seen = { frames: 0, widths: new Set<number>(), past: -Infinity };
      (window as unknown as { seen: typeof seen }).seen = seen;
      const look = () => {
        const card = document.querySelector(".composer-card")!.getBoundingClientRect();
        const send = document.querySelector(".composer-card .composer-actions .round-btn")!.getBoundingClientRect();
        seen.frames++;
        seen.widths.add(Math.round(card.width));
        seen.past = Math.max(seen.past, send.right - card.right);
        requestAnimationFrame(look);
      };
      requestAnimationFrame(look);
    });
    await page.setViewportSize({ width: to, height: 760 });
    await page.waitForTimeout(700);
    await expect.poll(resting).toBe(true);
    const seen = await page.evaluate(() => { const { frames, widths, past } = (window as unknown as { seen: { frames: number; widths: Set<number>; past: number } }).seen; return { frames, widths: widths.size, past }; });
    // The card did animate (more than its two resting widths were drawn), or there was nothing to look at.
    expect(seen.widths, `${from} to ${to}: ${seen.frames} frames`).toBeGreaterThan(2);
    expect(seen.past, `${from} to ${to}`).toBeLessThanOrEqual(0);
  };
  await narrow(390, 320);
  await narrow(900, 700);
  await sendAndWait(page, "narrowing frames");
  await narrow(900, 700);
  await narrow(390, 320);
});
