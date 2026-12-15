// render_html and browser_action for harnesses without an extension API
// (Claude Code, Codex, DeepSeek Harness, Grok Build, OpenCode): served over MCP
// (JSON-RPC 2.0, one message per line on stdio), with no dependencies. awui
// starts it per chat through the harness's MCP config with the chat's render
// endpoint in its environment:
//
//   AWUI_RENDER_URL    base, e.g. http://127.0.0.1:4783/api/render
//   AWUI_RENDER_TOKEN  the chat's render token, sent as X-Awui-Render-Token
//
// Without both it serves no tools. Tool names, descriptions and parameter
// schemas are not repeated here: tools/list fetches the catalogue from
// GET <url>/tools, and every call is forwarded to POST <url>/call. A success
// result's text carries the page reference line the adapters lift off; a
// failure is a result with isError true. The token only ever travels in the
// header, never in a message or a log.

import { createInterface } from "node:readline";

const URL_ENV = process.env.AWUI_RENDER_URL;
const TOKEN = process.env.AWUI_RENDER_TOKEN;
const TIMEOUT_MS = 10_000;
const LIST_TIMEOUT_MS = 10_000;

const text = (value) => ({ type: "text", text: value });
const failure = (message) => ({ content: [text(message)], isError: true });
const describe = (error) => (error instanceof Error ? error.message : String(error));

let loading = null;

/** The server's catalogue, fetched once and kept; a failed fetch is retried by the next request. */
function catalogue() {
  if (!loading) {
    loading = fetch(`${URL_ENV.replace(/\/$/, "")}/tools`, { headers: { "X-Awui-Render-Token": TOKEN }, signal: AbortSignal.timeout(LIST_TIMEOUT_MS) })
      .then(async (response) => {
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const body = await response.json();
        if (!Array.isArray(body?.tools)) throw new Error("the catalogue is not a tool list");
        return body;
      })
      .catch((error) => {
        loading = null;
        throw error;
      });
  }
  return loading;
}

const mcpTools = (body) =>
  body.tools.map((entry) => {
    const { name, parameters } = entry;
    const description = entry.description;
    return { name, description, inputSchema: parameters };
  });

async function guidance() {
  if (!URL_ENV || !TOKEN) return "";
  try {
    const body = await Promise.race([
      catalogue(),
      new Promise((resolve) => {
        const timer = setTimeout(() => resolve(null), 3000);
        timer.unref?.();
      }),
    ]);
    return typeof body?.instructions === "string" ? body.instructions : "";
  } catch {
    return "";
  }
}

async function forward(name, args) {
  let response;
  try {
    response = await fetch(`${URL_ENV.replace(/\/$/, "")}/call`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Awui-Render-Token": TOKEN },
      body: JSON.stringify({ tool: name, args: args ?? {} }),
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
  } catch (error) {
    return failure(`could not reach the chat's render endpoint: ${describe(error)}`);
  }
  let answer;
  try {
    answer = await response.json();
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
  return { content: [text(typeof answer.text === "string" ? answer.text : "")] };
}

const send = (message) => process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);

async function handle(message) {
  const { id, method, params } = message;
  // A notification (no id) needs no answer.
  if (id === undefined || id === null) return;
  if (method === "initialize") {
    const instructions = await guidance();
    return send({
      id,
      result: {
        protocolVersion: params?.protocolVersion ?? "2025-06-18",
        capabilities: { tools: {} },
        serverInfo: { name: "awui", title: "awui", version: "1" },
        ...(instructions ? { instructions } : {}),
      },
    });
  }
  if (method === "ping") return send({ id, result: {} });
  if (method === "tools/list") {
    if (!URL_ENV || !TOKEN) return send({ id, result: { tools: [] } });
    try {
      return send({ id, result: { tools: mcpTools(await catalogue()) } });
    } catch (error) {
      return send({ id, error: { code: -32603, message: `could not read the render tool catalogue: ${describe(error)}` } });
    }
  }
  if (method === "tools/call") {
    const name = params?.name;
    if (!URL_ENV || !TOKEN) return send({ id, error: { code: -32602, message: `Unknown tool: ${name}` } });
    const listed = await catalogue().catch(() => null);
    if (!listed || !listed.tools.some((tool) => tool?.name === name)) return send({ id, error: { code: -32602, message: `Unknown tool: ${name}` } });
    return send({ id, result: await forward(name, params?.arguments ?? {}) });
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
