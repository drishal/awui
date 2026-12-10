// The bounded Chromium driver the Rust server spawns for agent-page previews and
// `browser_action` (`src/server/render-preview.ts` and `render-browser.ts` are the golden).
// The server is the only writer: each stdin line is one JSON request, answered by exactly
// one JSON line on stdout. Chromium semantics, limits and error codes stay identical to
// TypeScript; Rust adds the process deadline and output cap around this protocol.
//
// Only the stored page's own `http://preview.awui/` document is ever served, from memory.
// Every other request, popup, download, service worker and WebRTC use is blocked, and each
// page's context is memory-only: no cookies, storage or profile survive it. There is no
// arbitrary navigation and no caller-supplied script anywhere in this file.
import readline from "node:readline";
import { createRequire } from "node:module";
import path from "node:path";

// Playwright's CommonJS backend resolves from the module the server names, the way
// binary-runtime.ts's packagedRequire finds `node_modules` beside the compiled binary.
const requireFrom = createRequire(process.argv[2] ? path.resolve(process.argv[2]) : import.meta.url);
const { chromium } = requireFrom("playwright-core");

const ORIGIN = "http://preview.awui/";
const CSP = "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'self'; sandbox allow-scripts allow-forms";
const WIDTH = 1280;
const HEIGHT = 900;
// Both figures are the TypeScript ones: a preview's whole run, a single action's step.
const PREVIEW_TIMEOUT_MS = 8000;
const ACTION_TIMEOUT = 6000;
const LAUNCH_ARGS = ["--force-webrtc-ip-handling-policy=disable_non_proxied_udp", "--disable-features=WebRtcHideLocalIpsWithMdns"];
const MAX_LIVE_PAGES = 16;
const THEME_MESSAGE = "awui-html-render/theme";
const THEME_FRAGMENT = "awui-theme";
const THEME_KEYS = ["--font-sans", "--font-mono", "--bg", "--surface", "--surface-2", "--border", "--text", "--text-2", "--muted", "--accent", "--accent-fg", "--accent-hover", "--link", "--danger", "--warn", "--ok", "--info", "--orange", "--thinking"];

const out = (message) => process.stdout.write(`${JSON.stringify(message)}\n`);
const fail = (id, code, message) => out({ id, ok: false, error: { code, message: String(message).replace(/\s+/g, " ").trim().slice(0, 500) } });
const oneLine = (text, max) => String(text ?? "").replace(/\s+/g, " ").trim().slice(0, max);

/** The preview's `:root` rule, sanitized exactly as render-preview.ts's themeVariableCss. */
function themeVariableCss(theme, appearance) {
  if (typeof theme !== "object" || theme === null || Array.isArray(theme)) theme = {};
  const rules = [];
  for (const key of THEME_KEYS) {
    const raw = theme[key];
    if (typeof raw !== "string" || raw === "") continue;
    if (!/^--[a-z0-9-]+$/.test(key) || raw.length > 1000) continue;
    const value = raw.replace(/[;{}<>]/g, "").trim();
    if (value === "") continue;
    rules.push(`${key}:${value};`);
    if (rules.length >= 20) break;
  }
  return `:root{color-scheme:${appearance === "light" ? "light" : "dark"};${rules.join("")}}`;
}

/**
 * One-shot preview: a private browser for the run, closed whatever happens.
 * Known errors are classified the way previewError() does; anything else is `failed`.
 */
async function preview(id, request) {
  let browser;
  try {
    const html = request.html;
    if (typeof html !== "string" || html.trim() === "") return fail(id, "failed", "HTML preview needs a document");
    try {
      browser = await chromium.launch({ headless: true, timeout: PREVIEW_TIMEOUT_MS });
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      if (/Executable doesn't exist|looks like Playwright was just installed/i.test(message)) {
        return fail(id, "browser_missing", "HTML preview is unavailable: the Playwright Chromium browser is not installed");
      }
      throw error;
    }
    const lines = [];
    const remember = (text) => {
      if (lines.length >= 20) return;
      const line = oneLine(text, 1000);
      if (line !== "") lines.push(line);
    };
    const context = await browser.newContext({ viewport: { width: WIDTH, height: HEIGHT }, deviceScaleFactor: 1, serviceWorkers: "block", acceptDownloads: false });
    context.setDefaultTimeout(PREVIEW_TIMEOUT_MS);
    context.setDefaultNavigationTimeout(PREVIEW_TIMEOUT_MS);
    const page = await context.newPage();
    page.on("console", (message) => remember(message.text()));
    page.on("pageerror", (error) => remember(`${error.name}: ${String(error.message).split("\n")[0]}`));
    await context.route(/.*/, async (route) => { try { await route.abort(); } catch { /* the run ended first */ } });
    await context.route(ORIGIN, async (route) => {
      try { await route.fulfill({ contentType: "text/html; charset=utf-8", headers: { "Content-Security-Policy": CSP, "X-Content-Type-Options": "nosniff" }, body: html }); } catch { /* the run ended first */ }
    });
    await page.goto(ORIGIN, { waitUntil: "networkidle", timeout: PREVIEW_TIMEOUT_MS });
    await page.addStyleTag({ content: themeVariableCss(request.theme, request.appearance) });
    const image = await page.screenshot({ type: "png", fullPage: false, scale: "css", timeout: PREVIEW_TIMEOUT_MS });
    out({ id, ok: true, image: image.toString("base64"), console: lines, width: WIDTH, height: HEIGHT });
  } catch (error) {
    if (error instanceof Error && error.name === "TimeoutError") return fail(id, "timeout", `HTML preview did not finish within ${PREVIEW_TIMEOUT_MS / 1000}s`);
    fail(id, "failed", `HTML preview failed: ${oneLine(error instanceof Error ? error.message.split("\n")[0] : error, 500)}`);
  } finally {
    await browser?.close().catch(() => undefined);
  }
}

// --- Actions: one shared Chromium, a memory-only context per chat/render page ---

/** The pages this process holds, keyed `chatId:renderId` in opening order. */
const live = new Map();
/** Actions on one key run one after another, never interleaved (render-browser.ts's lanes). */
const lanes = new Map();
let shared = null;

async function closePage(key) {
  const previous = live.get(key);
  live.delete(key);
  // Only this page's context goes; the shared browser outlives it for the other pages.
  if (previous) await previous.context.close().catch(() => undefined);
}

async function browserFor() {
  if (shared !== null && shared.isConnected()) return shared;
  shared = await chromium.launch({ headless: true, timeout: ACTION_TIMEOUT, args: LAUNCH_ARGS });
  return shared;
}

async function openPage(key, request) {
  const existing = live.get(key);
  if (existing) return existing;
  const browser = await browserFor();
  let context = null;
  try {
    context = await browser.newContext({ viewport: { width: WIDTH, height: HEIGHT }, serviceWorkers: "block", acceptDownloads: false });
    context.setDefaultTimeout(ACTION_TIMEOUT);
    await context.route(/.*/, async (route) => { try { await route.abort(); } catch { /* closed under it */ } });
    await context.route(ORIGIN, async (route) => {
      try { await route.fulfill({ contentType: "text/html", headers: { "Content-Security-Policy": CSP }, body: request.html }); } catch { /* closed under it */ }
    });
    const page = await context.newPage();
    const logs = [];
    page.on("console", (message) => { if (logs.length < 16) logs.push(oneLine(message.text(), 250)); });
    page.on("popup", (popup) => { void popup.close().catch(() => undefined); });
    const theme = request.theme;
    const fragment = theme ? `#${THEME_FRAGMENT}=${encodeURIComponent(JSON.stringify(theme))}` : "";
    await page.goto(`${ORIGIN}${fragment}`, { waitUntil: "domcontentloaded", timeout: ACTION_TIMEOUT });
    const created = { context, page, logs };
    live.set(key, created);
    if (live.size > MAX_LIVE_PAGES) {
      const first = live.keys().next().value;
      if (first) await closePage(first);
    }
    return created;
  } catch (error) {
    // A context this call could not finish is this call's to drop; the shared browser stays.
    await context?.close().catch(() => undefined);
    const error2 = new Error(oneLine(error instanceof Error ? error.message : "Unable to create the action context", 500));
    error2.awuiCode = "browser_execution_failed";
    throw error2;
  }
}

async function currentElements(page, selector) {
  return await page.locator(selector ?? "button, a[role='button'], input, textarea, select,[role='button'],[role='textbox']").evaluateAll((nodes) => nodes.slice(0, 40).map((node) => {
    const tag = node.tagName.toLowerCase();
    const name = tag === "input" ? node.getAttribute("id") || node.getAttribute("name") || node.value : tag === "textarea" ? node.value || node.id || node.getAttribute("name") : node.getAttribute("aria-label") || (node.textContent ?? "").replace(/\s+/g, " ").trim().slice(0, 80) || node.id || tag;
    return { role: node.getAttribute("role") || tag, label: typeof name === "string" ? name.slice(0, 200) : "(unnamed control)", selector: node.id ? `#${node.id}` : tag };
  }));
}

/** The theme as the frame's own message event; the caller never supplies page script. */
async function applyTheme(page, theme) {
  if (!theme) return;
  await page.evaluate(({ method, theme }) => {
    globalThis.dispatchEvent(new globalThis.MessageEvent("message", { data: { method, theme } }));
  }, { method: THEME_MESSAGE, theme });
}

async function execute(page, args) {
  const coded = (code, message) => { const error = new Error(message); error.awuiCode = code; return error; };
  if (args.action === "snapshot") return { elements: await currentElements(page, args.selector) };
  if (args.action === "click") {
    const target = page.locator(args.selector);
    if (await target.count() !== 1) throw coded("selector_ambiguous", "That selector must match exactly one actionable control in this page");
    const href = await target.getAttribute("href");
    if (href !== null && href !== "") throw coded("navigation_blocked", "Links that navigate away from this agent's preview are not supported; request only a control local to this page");
    await target.click({ noWaitAfter: true, timeout: ACTION_TIMEOUT });
    return { elements: await currentElements(page) };
  }
  if (args.action === "fill") {
    const target = page.locator(args.selector);
    if (await target.count() !== 1) throw coded("selector_ambiguous", "That selector must match exactly one editable input");
    const editable = await target.evaluate((el) => {
      const tag = el.tagName.toLowerCase();
      return ["input", "textarea", "select"].includes(tag) || el.getAttribute("contenteditable") === "true" || el.getAttribute("iscontenteditable") === "true";
    });
    if (!editable) throw coded("not_editable", "This control is not a standard input, select, editable textarea or contenteditable element");
    if (await target.evaluate((el) => el.getAttribute("contenteditable") === "true" || el.getAttribute("iscontenteditable") === "true")) {
      await target.evaluate((el, value) => { el.innerText = value; }, args.value);
    } else {
      const tag = await target.evaluate((el) => el.tagName.toLowerCase());
      if (tag === "select") {
        try { await target.selectOption({ label: args.value }); } catch { throw coded("invalid_input", "No option has that label; the field did not change"); }
      } else await target.fill(args.value);
    }
    return { elements: await currentElements(page) };
  }
  if (args.action === "scroll") {
    await page.evaluate((amount) => globalThis.scrollBy(0, amount), args.amount);
    return { elements: await currentElements(page) };
  }
  return { elements: await currentElements(page) };
}

async function action(id, request) {
  const key = request.key;
  if (request.action === "close") {
    const prior = lanes.get(key);
    if (prior) await prior.catch(() => undefined);
    lanes.delete(key);
    await closePage(key);
    return out({ id, ok: true, elements: [], console: [] });
  }
  const next = (lanes.get(key) ?? Promise.resolve()).then(async () => {
    const themed = request.action === "snapshot" || request.action === "screenshot";
    const session = await openPage(key, { html: request.html, theme: themed ? request.theme : undefined });
    if (themed) await applyTheme(session.page, request.theme);
    const result = await execute(session.page, request);
    const report = { elements: result.elements, console: session.logs.slice(0, 16) };
    if (request.action === "screenshot") {
      const image = await session.page.screenshot({ type: "png", fullPage: false });
      report.image = image.toString("base64");
    }
    return report;
  });
  lanes.set(key, next.catch(() => undefined));
  try {
    const report = await next;
    out({ id, ok: true, ...report });
  } catch (error) {
    fail(id, error?.awuiCode ?? (error instanceof Error && error.name === "TimeoutError" ? "timeout" : "browser_execution_failed"), error instanceof Error ? error.message : error);
  }
}

async function handle(line) {
  let request;
  try {
    request = JSON.parse(line);
  } catch {
    return out({ id: null, ok: false, error: { code: "bad_request", message: "One JSON object per line" } });
  }
  const id = typeof request.id === "string" ? request.id : null;
  try {
    if (request.op === "preview") return await preview(id, request);
    if (request.op === "action" && typeof request.key === "string") return await action(id, request);
    if (request.op === "close_page" && typeof request.key === "string") return await action(id, { ...request, action: "close" });
    if (request.op === "close_chat" && typeof request.chatId === "string") {
      for (const key of new Set([...live.keys(), ...lanes.keys()])) {
        if (key.startsWith(`${request.chatId}:`)) await action(null, { key, action: "close" });
      }
      return out({ id, ok: true });
    }
    if (request.op === "state") return out({ id, ok: true, browser: shared !== null, pages: live.size });
    if (request.op === "shutdown") {
      out({ id, ok: true });
      return void process.exit(0);
    }
    fail(id, "bad_request", `Unknown op: ${String(request.op).slice(0, 40)}`);
  } catch (error) {
    fail(id, "failed", oneLine(error instanceof Error ? error.message : error, 500));
  }
}

const input = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
input.on("line", (line) => {
  if (line.trim() === "") return;
  // Requests run independently: one looping page cannot stop another chat's close.
  void handle(line).catch((error) => fail(null, "failed", oneLine(error, 500)));
});
input.on("close", () => {
  // The server died or dropped its writer: leaving no browser behind is the whole point.
  void shared?.close().catch(() => undefined).finally(() => process.exit(0));
  setTimeout(() => process.exit(0), 2000).unref();
});
