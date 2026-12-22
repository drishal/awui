// The render tool's names and the normalization of its result into the
// reference a tool card carries. Four call shapes register it: the extension
// (Pi/omp) names it plain `render_html`; awui's MCP server
// (extensions/render-html-mcp.mjs) serves it to Claude Code, which calls it
// `mcp__awui__render_html`, and to OpenCode, which registers that server at
// runtime and names its tool `awui-r-<id>_render_html` (shared/awui-mcp.ts);
// and the omp session's built-in `xd://...` device (what this agent sees as
// `write xd://render_html`) runs it as a WRITE with that device path in its
// args. Its result's `details.htmlRender` holds
// { id, title, height }; only one of those exact shapes may carry it, so a
// result that imitates the shape without going through the render tool does
// not publish a page. An MCP result has no details: the MCP server puts the
// reference on its output's last line, which the adapter lifts off
// (splitRenderMarker). Live (chat.ts) and history (agent-events.ts) both read
// the reference through here so they agree.
import { AWUI_RENDER_MCP_SERVER, awuiOpenCodeTool } from "../../shared/awui-mcp.js";
import { HTML_RENDER_MAX_HEIGHT, HTML_RENDER_MIN_HEIGHT, type HtmlRenderRef } from "../../shared/protocol.js";
import { htmlRenderTitle } from "../../shared/html-render.js";
import { BROWSER_ACTION_TOOL_NAME, RENDER_MARKER, RENDER_TOOL_NAME } from "../../shared/render-tools.js";
import { ORCH_TOOLS } from "../orchestration/tools.js";
import { ORCH_MCP_SERVER } from "./render-extension.js";
export { RENDER_MARKER };

/** The MCP server Claude Code is given. */
export const HTML_RENDER_MCP_SERVER = AWUI_RENDER_MCP_SERVER;
/** The MCP tool as Claude Code names it (mcp__<server>__<tool>); Pi and omp's extension registers plain `render_html`. */
export const HTML_RENDER_MCP_TOOL = `mcp__${HTML_RENDER_MCP_SERVER}__${RENDER_TOOL_NAME}`;
export const BROWSER_ACTION_TOOL = `mcp__${HTML_RENDER_MCP_SERVER}__${BROWSER_ACTION_TOOL_NAME}`;
export const BROWSER_ACTION_TOOLS = [HTML_RENDER_MCP_TOOL, BROWSER_ACTION_TOOL];
/**
 * The orchestration tools as an MCP client names them (`mcp__awui-orchestrate__<tool>`),
 * from the catalogue itself so the allow list cannot drift from what is served.
 */
export function orchestrationMcpToolNames(): string[] {
  return ORCH_TOOLS.map((tool) => `mcp__${ORCH_MCP_SERVER}__${tool.name}`);
}

/** The same tool as other MCP clients write it. */
const HTML_RENDER_MCP_DOTTED = `${HTML_RENDER_MCP_SERVER}.${RENDER_TOOL_NAME}`;


/**
 * An MCP render result's text, the reference line taken off: the text the
 * card shows, and the details that line carried ({ htmlRender }), or none.
 * Only a render call's details are read (htmlRenderFromDetails), so a marker
 * printed by anything else publishes nothing.
 */
export function splitRenderMarker(output: string): { text: string; details?: { htmlRender: unknown } } {
  const at = output.lastIndexOf(`\n${RENDER_MARKER}`);
  const start = at >= 0 ? at + 1 : output.startsWith(RENDER_MARKER) ? 0 : -1;
  if (start < 0) return { text: output };
  const line = output.slice(start + RENDER_MARKER.length).split("\n")[0] ?? "";
  try {
    return { text: output.slice(0, Math.max(0, start - 1)).trimEnd(), details: { htmlRender: JSON.parse(line) as unknown } };
  } catch {
    return { text: output };
  }
}

/** The omp chat's built-in `xd://render_html` device arrives as a write with that path in its args. */
const XD_DEVICE_PREFIX = "xd://";
const XD_RENDER = `${XD_DEVICE_PREFIX}${RENDER_TOOL_NAME}`;

function isXdRenderWrite(toolName: string, args: unknown): boolean {
  return toolName === "write" && typeof args === "object" && args !== null && !Array.isArray(args) && (args as Record<string, unknown>).path === XD_RENDER;
}

/**
 * Whether a call is the render tool in one of its four shapes (extension, Claude Code's MCP
 * name, OpenCode's per-chat MCP name, the xd:// device write). Decided from the call's raw
 * args at its start, so a caller remembers only the answer, not the args (a write's args are
 * a whole file).
 */
export function isHtmlRenderCall(toolName: string, args: unknown): boolean {
  return toolName === RENDER_TOOL_NAME || toolName === HTML_RENDER_MCP_TOOL || toolName === HTML_RENDER_MCP_DOTTED || awuiOpenCodeTool(toolName, "render") === RENDER_TOOL_NAME || isXdRenderWrite(toolName, args);
}

/** The reference a tool result's `details.htmlRender` holds, or undefined when it is not one. */
export function htmlRenderFromDetails(toolName: string, args: unknown, details: unknown): HtmlRenderRef | undefined {
  // A tool's own result can imitate the shape; only the render tool may carry it.
  return isHtmlRenderCall(toolName, args) ? htmlRenderRef(details) : undefined;
}

/**
 * The session entry awui's Pi extension writes when a script's inner call published a page
 * (extensions/render-html.ts spells the same name). Pi keeps an inner call's name and arguments but
 * never its result, so this entry is the only record a reload can read.
 */
export const SCRIPT_PAGE_ENTRY = "awui-render-page";

/** A script page entry → the script's call id and its page, or null for any other entry. */
export function scriptPage(entry: Record<string, unknown>): { scriptCallId: string; page: HtmlRenderRef } | null {
  if (entry.type !== "custom" || entry.customType !== SCRIPT_PAGE_ENTRY) return null;
  const page = htmlRenderRef(entry.data);
  const id = page ? (entry.data as Record<string, unknown>).toolCallId : undefined;
  if (!page || typeof id !== "string" || !id.includes("/")) return null;
  return { scriptCallId: id.split("/")[0] as string, page };
}

/** A render call's result details → its page reference, or undefined when malformed. */
export function htmlRenderRef(details: unknown): HtmlRenderRef | undefined {
  if (typeof details !== "object" || details === null || Array.isArray(details)) return undefined;
  return readHtmlRenderRef((details as Record<string, unknown>).htmlRender);
}

function readHtmlRenderRef(value: unknown): HtmlRenderRef | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return undefined;
  const d = value as Record<string, unknown>;
  if (typeof d.id !== "string" || !/^[0-9a-f]{32}$/.test(d.id)) return undefined;
  if (typeof d.height !== "number" || !Number.isFinite(d.height)) return undefined;
  return {
    id: d.id,
    title: htmlRenderTitle(d.title),
    height: Math.min(HTML_RENDER_MAX_HEIGHT, Math.max(HTML_RENDER_MIN_HEIGHT, Math.round(d.height))),
  };
}
