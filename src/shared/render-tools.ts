// The one definition of awui's render tools: their names, descriptions, JSON
// schemas, instructions, page bounds and reference marker. protocol.ts re-exports
// the bounds for shared/server/client code, and render-token.ts re-exports the
// marker for the adapters that lift a page reference off a tool result. The
// catalogue file and GET /api/render/tools serve the same definitions to the
// Pi/omp extension and the stdio MCP server.
export const RENDER_TOOL_NAME = "render_html";
export const BROWSER_ACTION_TOOL_NAME = "browser_action";
export const RENDER_MARKER = "awui-html-render:";

/** Bounds for an agent-published HTML page (the harness's render tool). */
export const HTML_RENDER_MIN_HEIGHT = 80;
export const HTML_RENDER_MAX_HEIGHT = 2000;
export const HTML_RENDER_DEFAULT_HEIGHT = 320;
export const HTML_RENDER_MAX_TITLE = 200;
/** Largest HTML document the server keeps. */
export const HTML_RENDER_MAX_BYTES = 512 * 1024;

/** The theme variables the render_html description names; the reader's own palette. */
export const RENDER_THEME_VARS =
  "--bg --surface --surface-2 --border --text --text-2 --muted --accent --accent-hover --link --ok --danger --warn --info --orange --thinking --font-sans --font-mono";

export const RENDER_HTML_DESCRIPTION =
  "awui: show a finished HTML page (chart, table, diagram, mockup) inline in this chat, above your final text reply; call it before writing that reply. " +
  "Write one complete, self-contained document with inline <style> and <script> and no external <script src> for its logic (remote data urls over https are fine). " +
  "Style it from the reader's theme variables, already set on :root and matching the light or dark page around the frame: " +
  RENDER_THEME_VARS +
  ". The body starts with var(--bg) and var(--text); set only the rest. Keep the page short enough to read at a glance; a height below the content height makes the rest scroll inside the frame. " +
  "The reader already sees the page, so the reply should not announce it or say where it is: add only what the page doesn't say.";

export const BROWSER_ACTION_DESCRIPTION =
  "awui: take one bounded action on a page you rendered with render_html: snapshot (enumerate controls), click (a non-link button or local input), fill (text, textarea, editable or select), scroll, screenshot, or close. " +
  "Pass the page's renderId (the 32-hex id from render_html, not a URL); click and fill require one precise CSS selector (≤512 chars), fill requires a value (≤4096 chars), and scroll requires an integer amount within ±10000 CSS pixels. " +
  "A snapshot or screenshot may also carry the reader's current theme ({appearance: dark|light, variables}) for presentation only; click, fill, scroll and close must not pass theme. " +
  "No arbitrary URL, remote navigation, JavaScript evaluation, popup window, cookie, storage profile or remote network is permitted: only stored HTML on a fixed render origin is controllable. Use snapshot to see the controls before clicking or filling, and close an inactive page when done.";

export const RENDER_TOOLS = [
  {
    name: RENDER_TOOL_NAME,
    description: RENDER_HTML_DESCRIPTION,
    parameters: {
      type: "object",
      required: ["html", "title", "height"],
      properties: {
        html: { type: "string", description: "The complete HTML document." },
        title: { type: "string", description: "Short name for the page." },
        height: {
          type: "number",
          description: `Frame height in CSS pixels, ${HTML_RENDER_MIN_HEIGHT}-${HTML_RENDER_MAX_HEIGHT}; ${HTML_RENDER_DEFAULT_HEIGHT} is a good default. Shorter than the content and the rest scrolls.`,
        },
      },
    } as Record<string, unknown>,
  },
  {
    name: BROWSER_ACTION_TOOL_NAME,
    description: BROWSER_ACTION_DESCRIPTION,
    parameters: {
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
    } as Record<string, unknown>,
  },
] as const;

/** What a harness is told once about awui's render tools: MCP initialize instructions and the extension's guideline. */
export const RENDER_INSTRUCTIONS =
  "awui is the web UI running this chat. render_html shows a finished HTML page inline in the chat; browser_action drives a page you rendered. Both are awui's own tools, not a third-party server.";
