// render_html and browser_action for Pi and omp: a thin forwarder to the
// server's render tool endpoint. awui loads this into every Pi and omp child
// with -e and gives it the chat's render endpoint and catalogue:
//
//   AWUI_RENDER_URL         base, e.g. http://127.0.0.1:4783/api/render
//   AWUI_RENDER_TOKEN       the chat's render token, sent as X-Awui-Render-Token
//   AWUI_RENDER_TOOLS_FILE  the catalogue the server wrote before the spawn
//
// Tool names, descriptions and parameter schemas are not repeated here: the
// catalogue file is read synchronously so every tool is registered before Pi
// builds its first-turn loadout, and each is exposed directly. A call is
// forwarded to POST <url>/call; the server validates it and builds the result
// text, including the page reference line. The result's data carries the page
// reference this extension returns in details.htmlRender for the tool card.
import { readFileSync } from "node:fs";

interface ToolContent {
  type: "text";
  text: string;
}

interface ToolResult {
  content: ToolContent[];
  details: Record<string, unknown>;
  isError?: boolean;
}

interface RenderAnswer {
  ok?: boolean;
  text?: unknown;
  data?: unknown;
  code?: unknown;
  message?: unknown;
  error?: unknown;
}

interface Api {
  registerTool(tool: Record<string, unknown> & {
    execute(toolCallId: string, params: Record<string, unknown>): Promise<ToolResult>;
  }): void;
}

// Loaded twice (from a project's extensions folder and again with -e), it registers once.
const LOADED = Symbol.for("awui-render-html.loaded");
const TIMEOUT_MS = 10_000;

const text = (value: string): ToolContent => ({ type: "text", text: value });
const failure = (message: string): ToolResult => ({ content: [text(message)], details: {}, isError: true });

async function callTool(url: string, token: string, name: string, args: Record<string, unknown>): Promise<ToolResult> {
  let response: Response;
  try {
    response = await fetch(`${url.replace(/\/$/, "")}/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Awui-Render-Token": token },
      body: JSON.stringify({ tool: name, args: args ?? {} }),
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
  } catch (error) {
    return failure(`could not reach the chat's render endpoint: ${error instanceof Error ? error.message : String(error)}`);
  }
  let answer: RenderAnswer;
  try {
    answer = (await response.json()) as RenderAnswer;
  } catch {
    return failure(`the chat's render endpoint answered nothing readable (HTTP ${response.status})`);
  }
  if (!response.ok) {
    const detail = typeof answer?.message === "string" ? answer.message : typeof answer?.error === "string" ? answer.error : JSON.stringify(answer);
    return failure(`Page action refused (HTTP ${response.status})${detail ? `: ${detail}` : ""}`.slice(0, 400));
  }
  if (answer?.ok !== true) {
    const message =
      typeof answer?.text === "string"
        ? answer.text
        : `${typeof answer?.code === "string" ? answer.code : "unknown_error"}: ${typeof answer?.message === "string" ? answer.message : "the call failed"}`;
    return failure(message);
  }
  const data = typeof answer.data === "object" && answer.data !== null ? (answer.data as Record<string, unknown>) : {};
  const details: Record<string, unknown> = {};
  if (data.htmlRender !== undefined) details.htmlRender = data.htmlRender;
  if (typeof data.url === "string") details.url = data.url;
  return { content: [text(typeof answer.text === "string" ? answer.text : "")], details };
}

export default function renderHtml(pi: Api): void {
  const url = process.env.AWUI_RENDER_URL;
  const token = process.env.AWUI_RENDER_TOKEN;
  const file = process.env.AWUI_RENDER_TOOLS_FILE;
  if (!url || !token || !file) return;
  const registry = globalThis as Record<symbol, unknown>;
  if (registry[LOADED]) return;
  registry[LOADED] = true;

  let document: { tools?: unknown; instructions?: unknown };
  try {
    document = JSON.parse(readFileSync(file, "utf8")) as { tools?: unknown; instructions?: unknown };
  } catch {
    return;
  }
  if (!Array.isArray(document.tools)) return;
  const guideline = typeof document.instructions === "string" ? document.instructions.trim() : "";
  const definitions = document.tools;
  definitions.forEach((candidate, index) => {
    if (typeof candidate !== "object" || candidate === null) return;
    const definition = candidate as Record<string, unknown>;
    const name = typeof definition.name === "string" ? definition.name : "";
    if (!name) return;
    const rawDescription = definition.description;
    const description = typeof rawDescription === "string" ? rawDescription : "";
    const snippet = description.split(/(?<=\.)\s/)[0] ?? description;
    const entry: Record<string, unknown> = {
      name,
      label: `awui · ${name}`,
      exposure: "direct",
      parameters: definition.parameters ?? { type: "object", properties: {} },
      execute: (_toolCallId: string, params: Record<string, unknown>) => callTool(url, token, name, params ?? {}),
    };
    entry["description"] = description;
    if (snippet) entry["promptSnippet"] = snippet;
    if (index === 0 && guideline) entry["promptGuidelines"] = [guideline];
    pi.registerTool(entry as Record<string, unknown> & { execute(toolCallId: string, params: Record<string, unknown>): Promise<ToolResult> });
  });
}
