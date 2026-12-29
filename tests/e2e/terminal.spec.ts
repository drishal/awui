// The project terminal panel, driven the way a person uses it: a real PTY behind the libghostty-vt screen drawn on a
// canvas in the trusted iframe (/terminal-shell.html). The server runs /bin/sh here (global-setup.ts), so prompts and
// Tab behave the same on every machine. What is on screen is read through `screenText`, the one place that knows the
// renderer (a visually hidden <pre> mirrors the screen's text), so a different renderer changes that helper and not
// the tests.
import { expect, test, type FrameLocator, type Page } from "@playwright/test";
import { openChat, signInAndOpen } from "./helpers.js";

declare global {
  interface Window {
    /** Every resize the terminal frame posted to the app, newest last (recorded by the init script below). */
    __ptyResizes?: Array<{ cols: number; rows: number }>;
    __csp?: string[];
    /** requestAnimationFrame calls made in the terminal frame (counted by the init script below). */
    __raf?: number;
  }
}

test.beforeEach(async ({ page }) => {
  // Runs in every frame: the app records the grid the terminal frame reports, and each frame records CSP refusals.
  await page.addInitScript(() => {
    window.__csp = [];
    if (window.parent !== window) {
      const raf = window.requestAnimationFrame.bind(window);
      window.__raf = 0;
      window.requestAnimationFrame = (cb) => { window.__raf = (window.__raf ?? 0) + 1; return raf(cb); };
    }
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
  const text = await frame.locator("pre.term-text").textContent();
  return (text ?? "").split("\n").map((line) => line.replace(/\s+$/, "")).join("\n");
}

/** Wait until a line of the screen matches (the typed command's own echo never equals an output line). */
function expectScreen(frame: FrameLocator, pattern: RegExp) {
  return expect.poll(() => screenText(frame), { timeout: 10_000 }).toMatch(pattern);
}

/** Open the panel from a chat's header and wait for the shell's first prompt. */
async function openTerminal(page: Page, beforeOpen?: () => Promise<void>): Promise<FrameLocator> {
  await signInAndOpen(page);
  await openChat(page);
  await beforeOpen?.();
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  const frame = page.frameLocator('iframe[title="Terminal"]');
  // Whatever the shell's first prompt looks like, it has drawn something. The prompt is then pinned to "$ " from inside:
  // a bash started as sh reads /etc/bash.bashrc or ~/.bashrc, which can override the PS1 the server was given.
  await expectScreen(frame, /\S/);
  await frame.getByRole("textbox", { name: "Terminal input" }).focus();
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
for (const method of ["Ctrl+D", "exit"] as const) {
  test(`${method} closes the terminal pane`, async ({ page }) => {
    await openTerminal(page);
    if (method === "Ctrl+D") await page.keyboard.press("Control+d");
    else await run(page, "exit");
    await expect(page.getByRole("region", { name: /^Terminal for / })).toHaveCount(0);
  });
}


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

test("the pty starts at the grid the frame reported", async ({ page }) => {
  // The frame's first resize used to reach the panel before it had stored the terminal id, so the pty stayed
  // 80x24 while the frame was already fitted (SIZE_24 80 against a 31x43 frame, about one run in four).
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
  await frame.getByRole("textbox", { name: "Terminal input" }).focus();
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
  await expect(frame.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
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
  // The check above would mean nothing if the recorder were deaf: an inline style, which this frame's style-src ('self') refuses,
  // must show up in it. (Styles the renderer sets through the CSSOM are not violations, and are what it uses.)
  await inFrame?.evaluate(() => document.body.setAttribute("style", "outline: 1px solid red"));
  await expect.poll(async () => (await inFrame?.evaluate(() => window.__csp ?? [])) ?? []).toEqual([expect.stringContaining("style-src")]);
});

test("Ctrl+V reaches the shell as ^V, not as a paste", async ({ page }) => {
  const frame = await openTerminal(page);
  // The tty's own "literal next" is ^V too and would swallow it before cat sees it; turn that off.
  await run(page, "stty lnext undef");
  await run(page, "cat -v");
  await page.keyboard.press("Control+v");
  await page.keyboard.press("Enter");
  await expectScreen(frame, /^\^V$/m);
});

test.describe("the clipboard", () => {
  test.use({ permissions: ["clipboard-read", "clipboard-write"] });

  test("Ctrl+Shift+C copies a selection (a triple click selects a line), and Ctrl+Shift+V pastes", async ({ page }) => {
    const frame = await openTerminal(page);
    await run(page, "echo copyme_123");
    await expectScreen(frame, /^copyme_123$/m);
    // Where that line is on the canvas: its row in the screen text, and the canvas's own box.
    const row = (await screenText(frame)).split("\n").indexOf("copyme_123");
    expect(row).toBeGreaterThanOrEqual(0);
    const box = await frame.locator("canvas.term-canvas").boundingBox();
    const grid = await page.evaluate(() => window.__ptyResizes?.at(-1) ?? null);
    expect(box).not.toBeNull();
    expect(grid).not.toBeNull();
    const at = { x: (box?.x ?? 0) + 20, y: (box?.y ?? 0) + (((row + 0.5) * (box?.height ?? 0)) / (grid?.rows ?? 1)) };
    await page.mouse.click(at.x, at.y, { clickCount: 3 });
    await page.keyboard.press("Control+Shift+C");
    await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe("copyme_123");

    // The other way: text on the clipboard arrives at the shell (a tab in it is how cat -t shows it was pasted, not typed).
    await page.evaluate(() => navigator.clipboard.writeText("pasted\tvia\tclipboard"));
    // Wait for the shell to have started cat before pasting: a shell with line editing keeps bracketed paste on until it
    // runs the line, and a paste that beats it arrives wrapped in its markers (the sentinel prints only once it ran).
    await run(page, "echo CAT_READY; cat -vt");
    await expectScreen(frame, /^CAT_READY$/m);
    await page.keyboard.press("Control+Shift+V");
    await page.keyboard.press("Enter");
    await expectScreen(frame, /^pasted\^Ivia\^Iclipboard$/m);
  });

  test("selecting by dragging does not touch the clipboard", async ({ page }) => {
    const frame = await openTerminal(page);
    await page.evaluate(() => navigator.clipboard.writeText("kept_text"));
    await run(page, "echo dragme");
    await expectScreen(frame, /^dragme$/m);
    const box = await frame.locator("canvas.term-canvas").boundingBox();
    expect(box).not.toBeNull();
    await page.mouse.move((box?.x ?? 0) + 10, (box?.y ?? 0) + 10);
    await page.mouse.down();
    await page.mouse.move((box?.x ?? 0) + 200, (box?.y ?? 0) + 60, { steps: 5 });
    await page.mouse.up();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("kept_text");
  });
});

test("an idle terminal asks for no animation frames", async ({ page }) => {
  const frame = await openTerminal(page);
  const inFrame = page.frames().find((f) => f.url().endsWith("/terminal-shell.html"));
  expect(inFrame).toBeDefined();
  // Let the last output paint and its text mirror settle, then count over two quiet seconds.
  await expectScreen(frame, /READY_42/);
  await page.waitForTimeout(600);
  const before = (await inFrame?.evaluate(() => window.__raf ?? 0)) ?? 0;
  await page.waitForTimeout(2000);
  const after = (await inFrame?.evaluate(() => window.__raf ?? 0)) ?? 0;
  expect(after - before).toBeLessThanOrEqual(2);
});

test.describe("at a fractional display scale", () => {
  test.use({ deviceScaleFactor: 1.5 });

  test("the canvas is a whole number of device pixels, whole cells, and does not change from frame to frame", async ({ page }) => {
    const frame = await openTerminal(page);
    const canvas = frame.locator("canvas.term-canvas");
    const read = () => canvas.evaluate((el: HTMLCanvasElement) => ({ width: el.width, height: el.height, cssWidth: parseFloat(el.style.width), cssHeight: parseFloat(el.style.height), dpr: window.devicePixelRatio }));
    const grid = (await page.evaluate(() => window.__ptyResizes?.at(-1) ?? null)) as { cols: number; rows: number };
    const first = await read();
    expect(first.dpr).toBe(1.5);
    expect(Number.isInteger(first.width) && Number.isInteger(first.height)).toBe(true);
    expect(first.width % grid.cols).toBe(0); // a whole number of device pixels per cell
    expect(first.height % grid.rows).toBe(0);
    // The CSS size maps the backing store 1:1 onto device pixels (the style string keeps only a few decimals).
    expect(first.cssWidth * 1.5).toBeCloseTo(first.width, 0);
    expect(first.cssHeight * 1.5).toBeCloseTo(first.height, 0);
    // Output, and the frames it takes to draw: the canvas is not resized again.
    await run(page, "echo steady");
    await expectScreen(frame, /^steady$/m);
    await page.waitForTimeout(500);
    expect(await read()).toEqual(first);
  });
});

for (const scheme of ["light", "dark"] as const) {
  test(`looks right in the ${scheme} theme (screenshot kept for review)`, async ({ page }, testInfo) => {
    // The e2e server runs one dark scheme (theme.yaml); for the light look the page is put on the built-in light tokens.
    const frame = await openTerminal(page, async () => {
      if (scheme === "dark") return;
      await page.evaluate(() => {
        const root = document.documentElement;
        for (const name of [...root.style]) if (name.startsWith("--")) root.style.removeProperty(name);
        delete root.dataset.scheme;
        root.dataset.theme = "light";
      });
    });
    await run(page, "printf '\\033[31mred\\033[0m \\033[1mbold\\033[0m \\033[4munderline\\033[0m \\033[7minverse\\033[0m \\033[38;5;208m256\\033[0m\\n'");
    // Before the next line is typed: a terminal echoes keys at once, so one typed ahead lands in front of this output.
    await expectScreen(frame, /^red bold underline inverse 256$/m);
    await run(page, "echo 'wide: 日本語 émoji: 🙂 box: ┌─┐'");
    await expectScreen(frame, /^wide: 日本語 émoji: 🙂 box: ┌─┐$/m);
    await page.waitForTimeout(300);
    const region = page.getByRole("region", { name: /^Terminal for / });
    await region.screenshot({ path: testInfo.outputPath(`terminal-${scheme}.png`) });
    await testInfo.attach(`terminal-${scheme}`, { path: testInfo.outputPath(`terminal-${scheme}.png`), contentType: "image/png" });
  });
}

test("a reconnect starts the screen over and does not answer the replayed queries again", async ({ page }) => {
  // The event stream is played by the test, in the server's own framing: its first connection carries a replay with a
  // cursor-position query in it, then ends (the browser reconnects by itself); the second carries the replay of that same
  // output in two pieces (the query in the second), then live output with another query. A real shell would only get in
  // the way of counting what is written to it.
  let connections = 0;
  const writes: string[] = [];
  const event = (type: "replay" | "terminal", text: string) => `event: ${type}\ndata: ${JSON.stringify({ text })}\n\n`;
  const body = (...events: string[]) => `retry: 300\n\n${events.join("")}`;
  await page.route(/\/terminal\/[^/]+\/events$/, (route) => {
    connections++;
    if (connections === 1) return route.fulfill({ status: 200, contentType: "text/event-stream", body: body(event("replay", "FAKE_ONE\r\n\x1b[6n")) });
    if (connections === 2) return route.fulfill({ status: 200, contentType: "text/event-stream", body: body(event("replay", "FAKE_ONE\r\n"), event("replay", "\x1b[6n"), event("terminal", "FAKE_TWO\r\n\x1b[6n")) });
    return route.fulfill({ status: 204 }); // no more streams: the browser stops trying
  });
  page.on("request", (r) => { if (r.method() === "POST" && /\/terminal\/[^/]+\/write$/.test(r.url())) writes.push(r.postData() ?? ""); });
  await signInAndOpen(page);
  await openChat(page);
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  const frame = page.frameLocator('iframe[title="Terminal"]');
  try {
    await expectScreen(frame, /^FAKE_TWO$/m);
    await page.waitForTimeout(500);
    const lines = (await screenText(frame)).split("\n");
    expect(lines.filter((line) => line === "FAKE_ONE")).toHaveLength(1); // the replay replaced the screen; it did not stack on it
    expect(connections).toBeGreaterThanOrEqual(2);
    // One answer for the first connection's replay, none for the reconnect's (either piece), one for the live output after it.
    const answers = writes.filter((w) => w.includes("\\u001b["));
    expect(answers).toHaveLength(2);
  } finally {
    // The real PTY the panel created has no subscriber here; close it, or it counts against the workspace's five.
    await page.getByRole("button", { name: "Close terminal" }).click();
    await expect(page.getByRole("region", { name: /^Terminal for / })).toBeHidden();
  }
});

test("box-drawing characters join between rows (screenshot kept for review)", async ({ page }, testInfo) => {
  const frame = await openTerminal(page);
  // An htop-like frame: corners, a vertical bar on every row, a divider with tees, heavy and double lines, shades and blocks.
  await run(page, "echo '┌──┬──┐'; echo '│  │  │'; echo '│  │  │'; echo '├──┼──┤'; echo '│  │  │'; echo '└──┴──┘'");
  await run(page, "echo '┏━━┳━━┓'; echo '┃  ┃  ┃'; echo '┣━━╋━━┫'; echo '┃  ┃  ┃'; echo '┗━━┻━━┛'; echo '░▒▓█▀▄▌▐▖▗▘▙▚▛▜▝▞▟'; echo '╔══╗ ╭──╮'; echo '║  ║ │  │'; echo '╚══╝ ╰──╯'");
  await expectScreen(frame, /╚══╝ ╰──╯$/m);
  await page.waitForTimeout(300);
  const canvas = frame.locator("canvas.term-canvas");
  await canvas.screenshot({ path: testInfo.outputPath("terminal-box.png") });
  await testInfo.attach("terminal-box", { path: testInfo.outputPath("terminal-box.png"), contentType: "image/png" });
});

for (const scheme of ["dark", "light"] as const) {
  test(`the frame's first paint is ${scheme} for a ${scheme} browser, before the app's theme arrives`, async ({ page }) => {
    // The frame page on its own: no `start` message ever comes, so what it shows is its pre-theme default.
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto("/terminal-shell.html");
    await expect(page.locator("canvas.term-canvas")).toBeVisible();
    const look = await page.evaluate(() => {
      const canvas = document.querySelector("canvas.term-canvas") as HTMLCanvasElement;
      const px = canvas.getContext("2d")?.getImageData(canvas.width - 2, canvas.height - 2, 1, 1).data ?? [0, 0, 0];
      return { canvas: [px[0] ?? 0, px[1] ?? 0, px[2] ?? 0], root: getComputedStyle(document.getElementById("terminal") as HTMLElement).backgroundColor };
    });
    const luminance = ([r, g, b]: number[]) => (0.2126 * (r ?? 0) + 0.7152 * (g ?? 0) + 0.0722 * (b ?? 0)) / 255;
    const rootRgb = look.root.match(/\d+/g)?.slice(0, 3).map(Number) ?? [0, 0, 0];
    // The light run is the one that proves the sampled bottom-right pixel was painted at all: a canvas never painted reads
    // as transparent black, which the dark run alone would accept.
    if (scheme === "dark") {
      expect(luminance(look.canvas)).toBeLessThan(0.3);
      expect(luminance(rootRgb)).toBeLessThan(0.3);
    } else {
      expect(luminance(look.canvas)).toBeGreaterThan(0.7);
      expect(luminance(rootRgb)).toBeGreaterThan(0.7);
    }
  });
}

test("the frame stays transparent over a dark app when the OS is light", async ({ page }) => {
  // The app is forced dark while the browser says light: the frame document and its iframe element must still resolve the
  // same colour scheme, or the browser paints an opaque white backdrop behind a frame that has not painted yet.
  await page.emulateMedia({ colorScheme: "light" });
  // Hold the frame's script back, so the document exists but nothing has painted and no `start` has arrived.
  await page.route(/\/assets\/terminal-shell-[^/]+\.js$/, async (route) => { await new Promise((r) => setTimeout(r, 2500)); await route.continue(); });
  await signInAndOpen(page);
  await openChat(page);
  await page.evaluate(() => { document.documentElement.dataset.theme = "dark"; });
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  const iframe = page.locator('iframe[title="Terminal"]');
  await expect(iframe).toBeVisible();
  await page.waitForTimeout(700);
  const schemes = await iframe.evaluate((el: HTMLIFrameElement) => ({ element: getComputedStyle(el).colorScheme, frame: getComputedStyle(el.contentDocument?.documentElement as HTMLElement).colorScheme }));
  expect(schemes.element).toBe(schemes.frame);
  // What is on screen where the frame is: the app's dark surface, not white.
  const shot = (await iframe.screenshot()).toString("base64");
  const luminance = await page.evaluate(async (b64) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const canvas = document.createElement("canvas");
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    const ctx = canvas.getContext("2d") as CanvasRenderingContext2D;
    ctx.drawImage(bitmap, 0, 0);
    const [r = 0, g = 0, b = 0] = ctx.getImageData(Math.floor(bitmap.width / 2), Math.floor(bitmap.height / 2), 1, 1).data;
    return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
  }, shot);
  expect(luminance).toBeLessThan(0.5);
  // Let the script arrive and the terminal start, then close it (the real PTY would otherwise count against the five).
  const frame = page.frameLocator('iframe[title="Terminal"]');
  try {
    await expectScreen(frame, /\S/);
  } finally {
    await page.getByRole("button", { name: "Close terminal" }).click();
    await expect(page.getByRole("region", { name: /^Terminal for / })).toBeHidden();
  }
});

test("a linked computer's terminal sends the computers create contract", async ({ page }) => {
  // The linked-computer list is the panel's source now, not the retired mesh. The
  // create body must name the computer, its folder, and one stable request id; the
  // old peer fields never cross the wire.
  await page.route("**/api/computers", (route) => route.fulfill({
    status: 200,
    contentType: "application/json",
    body: JSON.stringify({ computers: [{
      id: "desk1234", name: "Desk", nickname: null, state: "online", paused: false,
      grant: { level: "see_sessions", folders: [], harnesses: [], ceiling: null, maxTasks: null, askFirst: false },
      outboundGrant: { level: "full_control", folders: ["/work"], harnesses: [], ceiling: "auto_edit", maxTasks: 4, askFirst: false },
      createdAt: 0, lastSeen: null,
    }] }),
  }));
  let created: Record<string, unknown> | null = null;
  await page.route("**/api/workspaces/*/terminal", async (route) => {
    if (route.request().method() !== "POST") return route.continue();
    const body = route.request().postDataJSON() as Record<string, unknown>;
    if (typeof body.computer !== "string") return route.continue();
    created = body;
    await route.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ id: "term-desk-e2e", createdAt: Date.now() }) });
  });
  await openTerminal(page);
  const panel = page.getByRole("region", { name: /^Terminal for / });
  await panel.getByRole("button", { name: "New terminal on…", exact: true }).click();
  await panel.getByRole("menuitem", { name: "New terminal on Desk", exact: true }).click();
  await panel.getByLabel("folder on Desk").fill("/work");
  await panel.getByRole("button", { name: "Open", exact: true }).click();
  await expect.poll(() => created).not.toBeNull();
  const body = created as unknown as Record<string, unknown>;
  expect(body.computer).toBe("desk1234");
  expect(body.computerCwd).toBe("/work");
  expect(body.clientRequestId).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/);
  expect(body.peer).toBeUndefined();
  expect(body.peerCwd).toBeUndefined();
});
