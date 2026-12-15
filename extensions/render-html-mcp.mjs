// render_html for harnesses without an extension API (Claude Code): the same
// tool as extensions/render-html.ts, served over MCP (JSON-RPC 2.0, one message
// per line on stdio), with no dependencies. awui starts it per chat through the
// harness's MCP config, with the chat's render endpoint in its environment:
//
//   AWUI_RENDER_URL    POST target, e.g. http://127.0.0.1:4783/api/render
//   AWUI_RENDER_TOKEN  the chat's render token, sent as X-Awui-Render-Token
//
// Without both it serves no tools. An MCP tool result carries only content,
// so the page's reference rides on its last line as `awui-html-render: {json}`;
// awui's adapter moves it into the tool's details (and off the text), and
// accepts it only from this tool.

import { createInterface } from "node:readline";

const URL_ENV = process.env.AWUI_RENDER_URL;
const TOKEN = process.env.AWUI_RENDER_TOKEN;
const MARKER = "awui-html-render:";
const DEFAULT_HEIGHT = 320;
const MIN_HEIGHT = 80;
const MAX_HEIGHT = 2000;
const MAX_HTML_BYTES = 512 * 1024;
const TIMEOUT_MS = 10_000;
const THEME_VARS = "--bg --surface --surface-2 --border --text --text-2 --muted --accent --accent-hover --link --ok --danger --warn --info --orange --thinking --font-sans --font-mono";

const TOOL = {
  name: "render_html",
  description:
    "awui: show a finished HTML page (chart, table, diagram, mockup) inline in this chat, above your final text reply; call it before writing that reply. " +
    "Write one complete, self-contained document with inline <style> and <script> and no external <script src> for its logic (remote data urls over https are fine). " +
    "Style it from the reader's theme variables, already set on :root and matching the light or dark page around the frame: " +
    THEME_VARS +
    ". The body starts with var(--bg) and var(--text); set only the rest. Keep the page short enough to read at a glance; a height below the content height makes the rest scroll inside the frame. " +
    "The reader already sees the page, so the reply should not announce it or say where it is: add only what the page doesn't say.",
  inputSchema: {
    type: "object",
    required: ["html", "title", "height"],
    properties: {
      html: { type: "string", description: "The complete HTML document." },
      title: { type: "string", description: "Short name for the page." },
      height: { type: "number", description: `Frame height in CSS pixels, ${MIN_HEIGHT}-${MAX_HEIGHT}; ${DEFAULT_HEIGHT} is a good default. Shorter than the content and the rest scrolls.` },
    },
  },
};

const BROWSER_TOOL = {
  name: "browser_action",
  description:
    "awui: take one bounded action on a page you rendered with render_html: snapshot (enumerate controls), click (a non-link button or local input), fill (text, textarea, editable or select), scroll, screenshot, or close. " +
    "Pass the page's renderId (the 32-hex id from render_html, not a URL); click and fill require one precise CSS selector (≤512 chars), fill requires a value (≤4096 chars), and scroll requires an integer amount within ±10000 CSS pixels. " +
    "A snapshot or screenshot may also carry the reader's current theme ({appearance: dark|light, variables}) for presentation only; click, fill, scroll and close must not pass theme. " +
    "No arbitrary URL, remote navigation, JavaScript evaluation, popup window, cookie, storage profile or remote network is permitted: only stored HTML on a fixed render origin is controllable. Use snapshot to see the controls before clicking or filling, and close an inactive page when done.",
  inputSchema: {
    type: "object",
    additionalProperties: false,
    required: ["renderId", "action"],
    properties: {
      renderId: { type: "string", pattern: "^[0-9a-f]{32}$", description: "The 32-hex page id returned by render_html (not a URL)." },
      action: { type: "string", enum: ["snapshot", "click", "fill", "scroll", "screenshot", "close"], description: "The one bounded per-page action or lifecycle command." },
      selector: { type: "string", minLength: 1, maxLength: 512, description: "One exact CSS control selector required for click/fill; optional on snapshot to restrict the listing." },
      value: { type: "string", maxLength: 4096, description: "For fill: text to type, or the label of the select option to choose." },
      amount: { type: "integer", minimum: -10000, maximum: 10000, description: "For scroll: signed integer offset in CSS pixels." },
      theme: {
        type: "object",
        additionalProperties: false,
        required: ["appearance", "variables"],
        properties: {
          appearance: { type: "string", enum: ["dark", "light"], description: "The reader's current page appearance." },
          variables: {
            type: "object",
            propertyNames: { pattern: "^--(?:bg|surface|surface-2|border|text|text-2|muted|accent|accent-fg|accent-hover|link|danger|warn|ok|info|orange|thinking|font-sans|font-mono)$" },
            additionalProperties: { type: "string", maxLength: 128 },
            description: "Theme CSS variables to apply while presenting the snapshot or screenshot.",
          },
        },
        description: "Optional current HtmlRenderTheme for snapshot and screenshot only; no executable CSS or JavaScript.",
      },
    },
  },
};

const text = (value) => ({ type: "text", text: value });
const failure = (message) => ({ content: [text(message)], isError: true });

async function render(args) {
  const html = typeof args?.html === "string" ? args.html : "";
  if (html.trim() === "") return failure("html is empty: pass a complete HTML document");
  const bytes = Buffer.byteLength(html, "utf8");
  if (bytes > MAX_HTML_BYTES) return failure(`html is ${(bytes / 1024).toFixed(0)} KB; the limit is ${MAX_HTML_BYTES / 1024} KB`);
  const title = typeof args.title === "string" && args.title.trim() !== "" ? args.title.trim() : "HTML";
  const height = Number.isFinite(args.height) ? Math.min(MAX_HEIGHT, Math.max(MIN_HEIGHT, Math.round(args.height))) : DEFAULT_HEIGHT;
  let page;
  try {
    const response = await fetch(URL_ENV, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Awui-Render-Token": TOKEN },
      body: JSON.stringify({ html, title, height }),
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
    if (!response.ok) {
      const detail = (await response.text().catch(() => "")).slice(0, 200);
      return failure(`the chat's render endpoint refused the page (HTTP ${response.status})${detail ? `: ${detail}` : ""}`);
    }
    page = await response.json();
  } catch (error) {
    return failure(`could not reach the chat's render endpoint: ${error instanceof Error ? error.message : String(error)}`);
  }
  const ref = JSON.stringify({ id: page.id, title, height });
  return { content: [text(`Rendered "${title}" into the chat. The page is above; do not describe or restate it in your reply.\n${MARKER} ${ref}`)] };
}

const send = (message) => process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);

/** The bounded page action: the server's strict schema is the validator, and both transports shape results here. */
async function browserAction(base, args) {
  let response;
  try {
    response = await fetch(`${base}/action`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Awui-Render-Token": TOKEN },
      body: JSON.stringify(args ?? {}),
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
  } catch (error) {
    return { content: [text(`page action unavailable: ${error instanceof Error ? error.message : String(error)}`)], isError: true };
  }
  const raw = await response.text();
  if (!response.ok) {
    let description = raw.trim();
    try {
      const parsed = JSON.parse(raw);
      if (typeof parsed?.message === "string") description = parsed.message;
      else if (typeof parsed?.error === "string") description = parsed.error;
    } catch { /* a non-JSON refusal stays its trimmed text */ }
    return { content: [text(`Page action refused (HTTP ${response.status})${description ? `: ${description}` : ""}`.slice(0, 400))], isError: true };
  }
  let message;
  try {
    message = JSON.parse(raw);
  } catch {
    return failure("page tool returned not a JSON result");
  }
  if (message === null || typeof message !== "object") return failure("page tool returned not a JSON result");
  return { content: [text(JSON.stringify(message))] };
}

async function handle(message) {
  const { id, method, params } = message;
  // A notification (no id) needs no answer.
  if (id === undefined || id === null) return;
  if (method === "initialize") {
    return send({
      id,
      result: {
        protocolVersion: params?.protocolVersion ?? "2025-06-18",
        capabilities: { tools: {} },
        serverInfo: { name: "awui", title: "awui", version: "1" },
        ...(URL_ENV && TOKEN
          ? { instructions: "awui is the web UI running this chat. render_html shows a finished HTML page inline in the chat; browser_action drives a page you rendered. Both are awui's own tools, not a third-party server." }
          : {}),
      },
    });
  }
  if (method === "ping") return send({ id, result: {} });
  if (method === "tools/list") return send({ id, result: { tools: URL_ENV && TOKEN ? [TOOL, BROWSER_TOOL] : [] } });
  if (method === "tools/call") {
    if (!URL_ENV || !TOKEN || ![TOOL.name, BROWSER_TOOL.name].includes(params?.name)) return send({ id, error: { code: -32602, message: `Unknown tool: ${params?.name}` } });
    if (params.name === TOOL.name) return send({ id, result: await render(params.arguments ?? {}) });
    return send({ id, result: await browserAction(URL_ENV.replace(/\/$/, ""), params.arguments) });
  }
  send({ id, error: { code: -32601, message: `Method not found: ${method}` } });
}

createInterface({ input: process.stdin, crlfDelay: Infinity }).on("line", (line) => {
  if (!line.trim()) return;
  let message;
  try {
    message = JSON.parse(line);
  } catch {
    return send({ id: null, error: { code: -32700, message: "Parse error" } });
  }
  void handle(message);
});
