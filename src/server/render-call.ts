// Server-side execution of awui's render tools for POST /api/render/call. The
// Pi/omp extension and the stdio MCP server forward here, so the server's Zod
// schemas validate both transports, the page is stored once, and the text the
// model reads (including the page-reference marker on its last line) is built
// here. The legacy /api/render and /api/render/action routes stay wired for one
// release and keep their own response shapes.
import { clampHtmlRenderHeight, htmlRenderTitle } from "../shared/html-render.js";
import { HTML_RENDER_DEFAULT_HEIGHT, HTML_RENDER_MAX_BYTES, RENDER_MARKER, BROWSER_ACTION_TOOL_NAME, RENDER_TOOL_NAME } from "../shared/render-tools.js";
import { renderActionSchema, renderHtmlArgsSchema } from "../shared/protocol.js";
import { ChatError, type Chat } from "./chats/chat.js";
import { saveHtmlRender, type SavedRender } from "./html-render.js";
import { rememberImage } from "./image-store.js";
import { performRenderAction } from "./render-browser.js";

export type RenderCallOutcome =
  | { ok: true; text: string; data: unknown }
  | { ok: false; text: string; code: string };

/** A freshly stored page, for an existing pin (the legacy /api/render route does the same). */
export interface RenderCallHooks {
  onPage?: (saved: SavedRender) => Promise<void> | void;
}

/** Run one render tool call as the calling chat. Validation errors throw ZodError/ChatError for the route to map. */
export async function callRenderTool(stateDir: string, chat: Chat, tool: string, rawArgs: unknown, hooks?: RenderCallHooks): Promise<RenderCallOutcome> {
  if (tool === RENDER_TOOL_NAME) {
    const args = renderHtmlArgsSchema.parse(rawArgs ?? {});
    const html = args.html;
    if (html.trim() === "") return { ok: false, code: "bad_render", text: "html is empty: pass a complete HTML document" };
    const bytes = Buffer.byteLength(html, "utf8");
    if (bytes > HTML_RENDER_MAX_BYTES)
      return { ok: false, code: "bad_render", text: `html is ${(bytes / 1024).toFixed(0)} KB; the limit is ${HTML_RENDER_MAX_BYTES / 1024} KB` };
    const title = htmlRenderTitle(args.title);
    const height = args.height !== undefined && Number.isFinite(args.height) ? clampHtmlRenderHeight(args.height) : HTML_RENDER_DEFAULT_HEIGHT;
    const saved = await saveHtmlRender(stateDir, { html, title, height });
    if (!saved) return { ok: false, code: "bad_render", text: "Empty or oversized HTML document" };
    await hooks?.onPage?.(saved);
    const ref = { id: saved.id, title: saved.title, height: saved.height };
    const url = `/api/chats/${chat.chatId}/html-render/${saved.id}`;
    const text = `Rendered "${ref.title}" into the chat. The page is above; do not describe or restate it in your reply.\n${RENDER_MARKER} ${JSON.stringify(ref)}`;
    return { ok: true, text, data: { htmlRender: ref, url } };
  }
  if (tool === BROWSER_ACTION_TOOL_NAME) {
    if (chat.owner) throw new ChatError(403, "bad_render_token", "Not this chat's render token");
    const result = await performRenderAction(stateDir, chat, renderActionSchema.parse(rawArgs ?? {}));
    const response: { renderId: string; action: string; elements: unknown[]; console: string[]; image?: { id: string; url: string } } = {
      renderId: result.renderId,
      action: result.action,
      elements: result.elements,
      console: result.console,
    };
    const image = result.image?.length ? rememberImage("image/png", result.image.toString("base64")) : undefined;
    if (image) response.image = { id: image.id, url: `/api/images/${image.id}` };
    return { ok: true, text: JSON.stringify(response), data: response };
  }
  throw new ChatError(400, "unknown_tool", `No such render tool: ${tool}`);
}
