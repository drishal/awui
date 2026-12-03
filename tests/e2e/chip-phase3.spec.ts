// GRO-56 Phase 3: chip face tint steps, pill ink/hover clipping, and direnv frost.
import { expect, test, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { newChat, sendAndWait, signInAndOpen } from "./helpers.js";

async function bgAlpha(page: Page, selector: string): Promise<number> {
  return page.locator(selector).first().evaluate((el) => {
    const c = getComputedStyle(el).backgroundColor;
    // rgba(r, g, b, a) or rgb(r g b / a)
    const m = c.match(/rgba?\(([^)]+)\)/);
    if (m) {
      const parts = m[1]!.split(/[\s,/]+/).filter(Boolean).map(Number);
      return parts.length >= 4 ? (parts[3] as number) : 1;
    }
    // color(srgb r g b / a) or color(srgb r g b)
    const s = c.match(/color\(\s*srgb\s+([^)]+)\)/);
    if (s) {
      const raw = s[1]!.trim();
      const [rgb, a] = raw.split("/").map((x) => x.trim());
      if (a !== undefined) return Number(a);
      const parts = rgb!.split(/\s+/).filter(Boolean);
      return parts.length >= 4 ? Number(parts[3]) : 1;
    }
    return -1;
  });
}

test("fine pointer: chip face is clear at rest, dock on hover, never blurred", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "make a todo list");
  const stack = page.getByTestId("status-stack");
  const chip = stack.locator(".stack-chip");
  const face = stack.locator(".chip-face").first();
  await expect(face).toBeAttached();

  // Resting face: --glass-tint-clear (84%). The chip may be opacity 0 when the dock is open on desktop,
  // but the computed background-color still reflects the tint.
  await expect.poll(() => bgAlpha(page, ".status-stack .chip-face")).toBeCloseTo(0.84, 2);
  await expect(face).toHaveCSS("backdrop-filter", "none");

  // Hover firms the face to --glass-tint-dock (92%). The chip is in-flow above the dock; move to it.
  await chip.scrollIntoViewIfNeeded();
  const box = await chip.boundingBox();
  if (box) await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await expect.poll(() => bgAlpha(page, ".status-stack .chip-face")).toBeCloseTo(0.92, 2);
  await expect(face).toHaveCSS("backdrop-filter", "none");
});

test("fine pointer: open chip hover/press clip stays on the 999px pill, not the padding ring", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "make a todo list");
  const stack = page.getByTestId("status-stack");
  const chip = stack.locator(".stack-chip");
  await expect(chip).toBeVisible();
  // Open on a desk the chip waits out of sight until the pointer is on it; a press then leaves its ink in the DOM.
  await chip.hover();
  await expect(chip).toHaveCSS("opacity", "1");

  // The corner of the button's box is in the padding ring, outside the pill face.
  const cornerHit = await chip.evaluate((el) => {
    const r = el.getBoundingClientRect();
    const x = r.left + 1;
    const y = r.top + 1;
    const hit = document.elementFromPoint(x, y);
    return hit?.closest(".chip-face") !== null;
  });
  expect(cornerHit).toBe(false);

  const box = (await chip.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  const clip = await chip.evaluate((el) => {
    const c = el.querySelector(".ripple-clip");
    if (!c) return null;
    const cs = getComputedStyle(c);
    const r = el.getBoundingClientRect();
    const cr = c.getBoundingClientRect();
    return {
      radius: cs.borderTopLeftRadius,
      insetTop: Math.round(cr.top - r.top),
      insetLeft: Math.round(cr.left - r.left),
      insetRight: Math.round(r.right - cr.right),
      insetBottom: Math.round(r.bottom - cr.bottom),
    };
  });
  expect(clip).not.toBeNull();
  expect(clip!.radius).toBe("999px");
  expect(clip!.insetTop).toBe(2);
  expect(clip!.insetBottom).toBe(2);
  expect(clip!.insetLeft).toBe(10);
  expect(clip!.insetRight).toBe(10);
  await page.mouse.up();
});

test.describe("coarse pointer", () => {
  // A touch tablet: a phone keeps no dock above the composer (status-place.ts), a tablet does, with a finger's chip.
  test.use({ viewport: { width: 834, height: 1112 }, hasTouch: true, isMobile: true });

  test("chip face stays at dock tint at rest and is never blurred", async ({ page, request }) => {
    // Made through the API: a tablet's sidebar is a drawer, and this test is about the dock, not getting to it.
    const root = process.env.AWUI_E2E_ROOT as string;
    const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json()) as { id: string };
    const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
    await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: "make a todo list", mode: "normal" } });
    await page.goto(`/#chat=${chat.chatId}`);
    const face = page.getByTestId("status-stack").locator(".chip-face").first();
    await expect(face).toBeVisible();
    await expect.poll(() => bgAlpha(page, ".status-stack .chip-face")).toBeCloseTo(0.92, 2);
    await expect(face).toHaveCSS("backdrop-filter", "none");
  });
});

const HAS_DIRENV = (() => {
  try {
    execFileSync("direnv", ["version"], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
})();

test("direnv row is frosted, not opaque", async ({ page }) => {
  test.skip(!HAS_DIRENV, "no direnv on this machine");
  const project = path.join(process.env.AWUI_E2E_ROOT as string, "direnv-phase3");
  mkdirSync(project, { recursive: true });
  writeFileSync(path.join(project, ".envrc"), "export AWUI_E2E_ENVRC=on\n");
  execFileSync("direnv", ["allow"], { cwd: project });
  await signInAndOpen(page, "direnv-phase3");
  await newChat(page);
  await sendAndWait(page, "hello");
  const row = page.getByTestId("direnv-row");
  await expect(row).toBeVisible();
  const alpha = await bgAlpha(page, '[data-testid="direnv-row"]');
  expect(alpha).toBeGreaterThan(0.6);
  expect(alpha).toBeLessThan(0.98);

  // Reduced transparency: the face goes nearly opaque.
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.emulateMedia({ colorScheme: "dark" });
  // Emulate reduced transparency via CDP.
  const client = await page.context().newCDPSession(page);
  await client.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-transparency", value: "reduce" }],
  });
  await expect.poll(() => bgAlpha(page, '[data-testid="direnv-row"]')).toBeGreaterThanOrEqual(0.98);
  const bf = await row.evaluate((el) => getComputedStyle(el).backdropFilter);
  expect(bf).toBe("none");
});
