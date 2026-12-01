// The project terminal panel, driven the way a person uses it: a real PTY behind xterm in the trusted iframe
// (/terminal-shell.html). The server runs /bin/sh here (global-setup.ts), so prompts and Tab behave the same
// on every machine. What is on screen is read through `screenText`, the one place that knows the renderer
// (today xterm's DOM rows), so a different renderer changes that helper and not the tests.
import { expect, test, type FrameLocator, type Page } from "@playwright/test";
import { openChat, signInAndOpen } from "./helpers.js";

declare global {
  interface Window {
    /** Every resize the terminal frame posted to the app, newest last (recorded by the init script below). */
    __ptyResizes?: Array<{ cols: number; rows: number }>;
    __csp?: string[];
  }
}

test.beforeEach(async ({ page }) => {
  // Runs in every frame: the app records the grid the terminal frame reports, and each frame records CSP refusals.
  await page.addInitScript(() => {
    window.__csp = [];
    document.addEventListener("securitypolicyviolation", (e) => window.__csp?.push(`${e.violatedDirective} ${e.blockedURI}`));
    if (window.parent === window) {
      window.__ptyResizes = [];
      window.addEventListener("message", (e) => {
        const d = e.data as { method?: string; cols?: number; rows?: number } | null;
        if (d && d.method === "resize" && typeof d.cols === "number" && typeof d.rows === "number") window.__ptyResizes?.push({ cols: d.cols, rows: d.rows });
      });
    }
  });
});

/** The terminal frame's visible text, one line per row (trailing blanks cut). */
async function screenText(frame: FrameLocator): Promise<string> {
  const rows = await frame.locator(".xterm-rows > div").evaluateAll((els) => els.map((el) => (el.textContent ?? "").replace(/ /g, " ").replace(/\s+$/, "")));
  return rows.join("\n");
}

/** Wait until a line of the screen matches (the typed command's own echo never equals an output line). */
function expectScreen(frame: FrameLocator, pattern: RegExp) {
  return expect.poll(() => screenText(frame), { timeout: 10_000 }).toMatch(pattern);
}

/** Open the panel from a chat's header and wait for the shell's first prompt. */
async function openTerminal(page: Page): Promise<FrameLocator> {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  const frame = page.frameLocator('iframe[title="Terminal"]');
  // Whatever the shell's first prompt looks like, it has drawn something. The prompt is then pinned to "$ " from inside:
  // a bash started as sh reads /etc/bash.bashrc or ~/.bashrc, which can override the PS1 the server was given.
  await expectScreen(frame, /\S/);
  await frame.locator(".xterm-helper-textarea").focus();
  await run(page, "PS1='$ '");
  await run(page, "echo READY_$((6*7))");
  await expectScreen(frame, /^READY_42$/m);
  return frame;
}

/** Type a line into the focused terminal and press Enter. */
async function run(page: Page, line: string): Promise<void> {
  await page.keyboard.type(line);
  await page.keyboard.press("Enter");
}

test("the terminal panel runs a command and shows its output", async ({ page }) => {
  const frame = await openTerminal(page);
  await run(page, "echo hi");
  await expectScreen(frame, /^hi$/m);
});

test("the shell has a real controlling terminal: tty names a pty and ^C interrupts a job", async ({ page }) => {
  const frame = await openTerminal(page);
  await run(page, "tty");
  await expectScreen(frame, /^\/dev\/pts\/\d+$/m);
  // The job prints its own pid, so ^C is sent only once it is the foreground job.
  await run(page, "sh -c 'echo JOB_$$; exec sleep 30'");
  await expectScreen(frame, /^JOB_\d+$/m);
  await page.keyboard.press("Control+c");
  // Typing right after ^C is safe: every keystroke goes through the frame's one serialized write queue, so the
  // shell sees them in order.
  await run(page, "echo STATUS_$?");
  await expectScreen(frame, /^STATUS_130$/m);
});

test.fixme("the pty starts at the grid the frame reported", async ({ page }) => {
  // Today's panel can drop the frame's first resize message: it arrives before React has stored the terminal id
  // from the "created" message, so the pty stays 80x24 while xterm is already fitted (seen as SIZE_24 80 against a
  // 43x31 frame, about one run in four). The new renderer must pass this (GRO-32 commit 5).
  const frame = await openTerminal(page);
  const grid = await page.evaluate(() => window.__ptyResizes?.at(-1) ?? null);
  expect(grid).not.toBeNull();
  await run(page, "echo SIZE_$(stty size)");
  await expectScreen(frame, new RegExp(`^SIZE_${grid?.rows} ${grid?.cols}$`, "m"));
});

test("stty size follows a resize of the window, matching the grid the frame reported", async ({ page }) => {
  const frame = await openTerminal(page);
  const lastGrid = () => page.evaluate(() => window.__ptyResizes?.at(-1) ?? null);
  await expect.poll(lastGrid).not.toBeNull();
  const first = (await lastGrid()) as { cols: number; rows: number };
  // Shrink the window: the frame refits, reports the new grid, and the server resizes the pty.
  const viewport = page.viewportSize() as { width: number; height: number };
  await page.setViewportSize({ width: viewport.width - 240, height: viewport.height - 160 });
  // The layout decides which way the columns move; either way the reported grid is no longer the first one.
  await expect.poll(async () => JSON.stringify(await lastGrid())).not.toBe(JSON.stringify(first));
  const second = (await lastGrid()) as { cols: number; rows: number };
  await frame.locator(".xterm-helper-textarea").focus();
  // The POST that resizes the pty follows the message; asking again until the shell agrees keeps this off a fixed sleep.
  await expect.poll(async () => {
    await run(page, "echo SIZE_$(stty size)");
    return screenText(frame);
  }, { timeout: 10_000 }).toMatch(new RegExp(`^SIZE_${second.rows} ${second.cols}$`, "m"));
});

test("Tab reaches the shell and focus stays in the terminal", async ({ page }) => {
  const frame = await openTerminal(page);
  await run(page, "cat -vt");
  await page.keyboard.press("Tab");
  // cat answers whole lines: the Tab arrives, then Enter ends the line and cat -t shows it as ^I.
  await page.keyboard.press("Enter");
  await expectScreen(frame, /^\^I$/m);
  // Tab is the shell's, not the page's: focus is still the terminal's input, not the next control of the app.
  await expect(frame.locator(".xterm-helper-textarea")).toBeFocused();
  await expect(page.locator("iframe[title=\"Terminal\"]")).toBeFocused();
});

test("Alt+b reaches the shell as ESC b", async ({ page }) => {
  test.skip(process.platform === "darwin", "on macOS the Option key composes characters unless the terminal treats it as Meta");
  const frame = await openTerminal(page);
  await run(page, "cat -v");
  await page.keyboard.press("Alt+b");
  await expectScreen(frame, /\^\[b/);
});

test("the terminal frame raises no CSP violations", async ({ page }) => {
  const frame = await openTerminal(page);
  await run(page, "echo clean");
  await expectScreen(frame, /^clean$/m);
  const inFrame = page.frames().find((f) => f.url().endsWith("/terminal-shell.html"));
  expect(inFrame).toBeDefined();
  expect(await inFrame?.evaluate(() => window.__csp ?? [])).toEqual([]);
});
