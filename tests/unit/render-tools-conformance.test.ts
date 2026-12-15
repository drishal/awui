// Conformance for the render tools: the real Pi/omp extension and the real stdio
// MCP server are one product contract. Both run against one test server and must
// list the same tools with the same descriptions and schemas, shape every answer
// (text, error state, page reference) the same way, and forward theme identically
// so the server's strict renderActionSchema is the only validator.
import { spawn, type ChildProcess } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import readline from "node:readline";
import { afterEach, describe, expect, it } from "vitest";
import type { ChatSnapshot } from "../../src/shared/protocol.js";
import { RENDER_INSTRUCTIONS, RENDER_TOOLS } from "../../src/shared/render-tools.js";
import { saveHtmlRender } from "../../src/server/html-render.js";
import { htmlRenderFromDetails, splitRenderMarker } from "../../src/server/harness/render-token.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";

interface ToolContent {
  type: string;
  text: string;
}

interface ToolResult {
  content: ToolContent[];
  details?: Record<string, unknown>;
  isError?: boolean;
  tools?: Array<{ name: string; description: string; inputSchema: unknown }>;
}

interface ExtensionTool {
  name: string;
  label: string;
  description: string;
  promptSnippet?: string;
  exposure?: string;
  parameters: unknown;
  execute(toolCallId: string, params: Record<string, unknown>): Promise<ToolResult>;
}

const MCP_SERVER = path.join(import.meta.dirname, "..", "..", "extensions", "render-html-mcp.mjs");

let app: TestApp | null = null;
const children: ChildProcess[] = [];

afterEach(async () => {
  for (const child of children.splice(0)) child.kill();
  delete process.env.AWUI_RENDER_URL;
  delete process.env.AWUI_RENDER_TOKEN;
  delete process.env.AWUI_RENDER_TOOLS_FILE;
  delete (globalThis as Record<symbol, unknown>)[Symbol.for("awui-render-html.loaded")];
  await app?.close();
  app = null;
});

/** Load the real extension against a fake Pi extension API and return its registered tools. */
async function extensionTools(url: string, token: string, catalogue: string): Promise<ExtensionTool[]> {
  process.env.AWUI_RENDER_URL = url;
  process.env.AWUI_RENDER_TOKEN = token;
  process.env.AWUI_RENDER_TOOLS_FILE = catalogue;
  delete (globalThis as Record<symbol, unknown>)[Symbol.for("awui-render-html.loaded")];
  const tools: ExtensionTool[] = [];
  const mod = (await import("../../extensions/render-html.js")) as unknown as { default: (pi: { registerTool(tool: ExtensionTool): void }) => void };
  mod.default({ registerTool: (tool) => tools.push(tool) });
  return tools;
}

/** The real stdio MCP server, with numbered JSON-RPC calls. */
function mcpClient(env: Record<string, string>) {
  const child = spawn(process.execPath, [MCP_SERVER], { env: { ...process.env, ...env }, stdio: ["pipe", "pipe", "inherit"] });
  children.push(child);
  const waiting = new Map<number, (message: { result?: ToolResult; error?: { message: string } }) => void>();
  readline.createInterface({ input: child.stdout }).on("line", (line) => {
    const message = JSON.parse(line) as { id: number; result?: ToolResult; error?: { message: string } };
    waiting.get(message.id)?.(message);
  });
  let nextId = 0;
  return {
    call: (method: string, params?: unknown) =>
      new Promise<{ result?: ToolResult; error?: { message: string } }>((resolve) => {
        const id = ++nextId;
        waiting.set(id, resolve);
        child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
      }),
    stop: () => child.kill(),
  };
}

const textOf = (result: ToolResult): string => (result.content ?? []).map((part) => part.text).join("\n");
const maskIds = (text: string): string => text.replace(/[0-9a-f]{32}/g, "<id>");

describe("render tools conformance", () => {
  it("registers identical tools and returns identical results through the Pi/omp extension and the stdio MCP server", async () => {
    app = await makeTestApp();
    const agent = await signedIn(app);
    const workspace = (await agent.post("/api/workspaces/open").send({ path: app.project })).body as { id: string };
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: workspace.id })).body as ChatSnapshot;
    const token = app.manager.get(chat.chatId).render?.token;
    if (!token) throw new Error("fake chat was given no render token");
    const url = `http://127.0.0.1:${app.port}/api/render`;
    const catalogue = path.join(app.stateDir, "render", "tools.json");

    const extension = await extensionTools(url, token, catalogue);
    const mcp = mcpClient({ AWUI_RENDER_URL: url, AWUI_RENDER_TOKEN: token });
    try {
      const initialized = await mcp.call("initialize", { protocolVersion: "2025-06-18" });
      expect(initialized.result).toMatchObject({ protocolVersion: "2025-06-18", capabilities: { tools: {} } });
      const listed = (await mcp.call("tools/list")).result?.tools ?? [];
      expect(extension.map((tool) => tool.name)).toEqual(["render_html", "browser_action"]);
      for (const tool of extension) expect(tool.exposure).toBe("direct");
      expect(listed.map((tool) => tool.name)).toEqual(extension.map((tool) => tool.name));
      for (const [index, tool] of extension.entries()) {
        const peer = listed[index];
        expect(peer?.description).toBe(tool.description);
        expect(peer?.inputSchema).toEqual(tool.parameters);
      }

      // The browser_action JSON schema mirrors the server's strict renderActionSchema constraints.
      const browser = extension.find((tool) => tool.name === "browser_action");
      const schema = browser?.parameters as {
        additionalProperties?: boolean;
        required?: string[];
        properties?: Record<string, { enum?: string[]; pattern?: string; minLength?: number; maxLength?: number; minimum?: number; maximum?: number; type?: string; properties?: Record<string, unknown>; additionalProperties?: unknown }>;
      };
      expect(schema.additionalProperties).toBe(false);
      expect(schema.required).toEqual(["renderId", "action"]);
      expect(schema.properties?.action?.enum).toEqual(["snapshot", "click", "fill", "scroll", "screenshot", "close"]);
      expect(schema.properties?.renderId?.pattern).toBe("^[0-9a-f]{32}$");
      expect(schema.properties?.selector).toMatchObject({ type: "string", minLength: 1, maxLength: 512 });
      expect(schema.properties?.value).toMatchObject({ type: "string", maxLength: 4096 });
      expect(schema.properties?.amount).toMatchObject({ type: "integer", minimum: -10000, maximum: 10000 });
      expect(schema.properties?.theme).toMatchObject({ type: "object", additionalProperties: false, required: ["appearance", "variables"] });
      expect((schema.properties?.theme?.properties as { appearance?: { enum?: string[] } } | undefined)?.appearance?.enum).toEqual(["dark", "light"]);

      const extTool = (name: string): ExtensionTool => {
        const found = extension.find((tool) => tool.name === name);
        if (!found) throw new Error(`extension lacks ${name}`);
        return found;
      };
      const callExtension = (name: string, args: Record<string, unknown>) => extTool(name).execute("tool-call", args);
      const callMcp = async (name: string, args: Record<string, unknown>): Promise<ToolResult> => {
        const answer = await mcp.call("tools/call", { name, arguments: args });
        if (answer.error) throw new Error(answer.error.message);
        if (!answer.result) throw new Error("MCP call answered no result");
        return answer.result;
      };
      const same = async (name: string, args: Record<string, unknown>): Promise<{ extension: ToolResult; mcp: ToolResult }> => {
        const extensionResult = await callExtension(name, args);
        const mcpResult = await callMcp(name, args);
        expect(textOf(mcpResult)).toBe(textOf(extensionResult));
        expect(mcpResult.isError === true).toBe(extensionResult.isError === true);
        return { extension: extensionResult, mcp: mcpResult };
      };

      // render_html: the same text, height clamp, marker and page reference through both transports.
      const pageArgs = { html: "<!doctype html><h1>Conformance</h1>", title: "Conformance Chart", height: 9999 };
      const extensionPage = await callExtension("render_html", pageArgs);
      const mcpPage = await callMcp("render_html", pageArgs);
      expect(extensionPage.isError).not.toBe(true);
      expect(mcpPage.isError).not.toBe(true);
      const extensionSplit = splitRenderMarker(textOf(extensionPage));
      const mcpSplit = splitRenderMarker(textOf(mcpPage));
      expect(extensionSplit.text).toBe('Rendered "Conformance Chart" into the chat. The page is above; do not describe or restate it in your reply.');
      expect(mcpSplit.text).toBe(extensionSplit.text);
      expect(maskIds(textOf(mcpPage))).toBe(maskIds(textOf(extensionPage)));
      const extensionRef = htmlRenderFromDetails("render_html", {}, extensionPage.details);
      const mcpRef = htmlRenderFromDetails("mcp__awui__render_html", {}, mcpSplit.details);
      expect(extensionRef).toMatchObject({ title: "Conformance Chart", height: 2000 });
      expect(mcpRef).toMatchObject({ title: "Conformance Chart", height: 2000 });
      expect(extensionRef?.id).toMatch(/^[0-9a-f]{32}$/);
      expect(mcpRef?.id).toMatch(/^[0-9a-f]{32}$/);
      expect(extensionPage.details?.htmlRender).toEqual(extensionSplit.details?.htmlRender);

      // render_html refusals: the same client-side bounds and failure text.
      const empty = await same("render_html", { html: "   ", title: "x", height: 100 });
      expect(empty.extension.isError).toBe(true);
      expect(textOf(empty.extension)).toBe("html is empty: pass a complete HTML document");
      const oversized = await same("render_html", { html: "x".repeat(512 * 1024 + 1), title: "x", height: 100 });
      expect(oversized.extension.isError).toBe(true);
      expect(textOf(oversized.extension)).toContain("the limit is 512 KB");

      // A stored page owned by this chat lets browser_action succeed without launching a browser.
      const html = "<!doctype html><p id='status'>Before</p><button id='go'>Go</button>";
      const saved = await saveHtmlRender(app.stateDir, { html, title: "Conformance page", height: 240 });
      if (!saved) throw new Error("could not store conformance page");
      const live = app.manager.get(chat.chatId);
      live.apply({ type: "tool_start", toolCallId: "conf-1", name: "render_html", args: { html, title: saved.title, height: saved.height } });
      live.apply({ type: "tool_end", toolCallId: "conf-1", output: "published page", isError: false, details: { htmlRender: { id: saved.id, title: saved.title, height: saved.height } } });

      const closed = await same("browser_action", { renderId: saved.id, action: "close" });
      expect(closed.extension.isError).not.toBe(true);
      expect(JSON.parse(textOf(closed.extension))).toEqual({ renderId: saved.id, action: "close", elements: [], console: [] });

      // Theme is forwarded as given: a valid snapshot theme reaches the server, and a theme on click is refused by
      // the strict union identically on both transports instead of one stripping it.
      const invalidTheme = await same("browser_action", {
        renderId: saved.id,
        action: "snapshot",
        theme: { appearance: "dark", variables: { "--evil": "red" } },
      });
      expect(invalidTheme.extension.isError).toBe(true);
      expect(textOf(invalidTheme.extension)).toContain("Page action refused (HTTP 400)");
      const clickTheme = await same("browser_action", {
        renderId: saved.id,
        action: "click",
        selector: "#go",
        theme: { appearance: "dark", variables: { "--bg": "#000000" } },
      });
      expect(clickTheme.extension.isError).toBe(true);
      expect(textOf(clickTheme.extension)).toContain("Page action refused (HTTP 400)");

      // The strict schema's other bounds are the server's answer, identical through both transports.
      const badId = await same("browser_action", { renderId: "not-a-render-id", action: "snapshot" });
      expect(badId.extension.isError).toBe(true);
      expect(textOf(badId.extension)).toContain("Page action refused (HTTP 400)");
    } finally {
      mcp.stop();
    }
  });

  it("registers every render tool synchronously from the catalogue file without fetching", async () => {
    const directory = mkdtempSync(path.join(tmpdir(), "awui-render-sync-"));
    const catalogue = path.join(directory, "tools.json");
    writeFileSync(catalogue, JSON.stringify({ tools: RENDER_TOOLS, instructions: RENDER_INSTRUCTIONS }));
    const realFetch = globalThis.fetch;
    globalThis.fetch = (async () => {
      throw new Error("no fetch at load");
    }) as unknown as typeof fetch;
    try {
      const tools = await extensionTools("http://127.0.0.1:1/api/render", "tok", catalogue);
      expect(tools.map((tool) => tool.name)).toEqual(["render_html", "browser_action"]);
      for (const tool of tools) expect(tool.exposure).toBe("direct");
    } finally {
      globalThis.fetch = realFetch;
      rmSync(directory, { recursive: true, force: true });
    }
  });

  it("forwards the same browser_action request body, theme included, from both transports", async () => {
    const seen: unknown[] = [];
    const endpoint = http.createServer((req, res) => {
      let body = "";
      req.on("data", (chunk) => (body += chunk));
      req.on("end", () => {
        res.setHeader("content-type", "application/json");
        if (req.url === "/api/render/tools") {
          res.end(JSON.stringify({ tools: RENDER_TOOLS, instructions: RENDER_INSTRUCTIONS }));
          return;
        }
        seen.push(JSON.parse(body));
        const response = { renderId: "a".repeat(32), action: "snapshot", elements: [], console: [] };
        res.end(JSON.stringify({ ok: true, text: JSON.stringify(response), data: response }));
      });
    });
    await new Promise<void>((resolve) => endpoint.listen(0, "127.0.0.1", resolve));
    const url = `http://127.0.0.1:${(endpoint.address() as AddressInfo).port}/api/render`;
    const directory = mkdtempSync(path.join(tmpdir(), "awui-render-catalogue-"));
    const catalogue = path.join(directory, "tools.json");
    writeFileSync(catalogue, JSON.stringify({ tools: RENDER_TOOLS, instructions: RENDER_INSTRUCTIONS }));
    const extension = await extensionTools(url, "tok", catalogue);
    const browser = extension.find((tool) => tool.name === "browser_action");
    if (!browser) throw new Error("extension lacks browser_action");
    const mcp = mcpClient({ AWUI_RENDER_URL: url, AWUI_RENDER_TOKEN: "tok" });
    try {
      const snapshotArgs = { renderId: "a".repeat(32), action: "snapshot", theme: { appearance: "dark", variables: { "--bg": "#111111" } } };
      const clickArgs = { renderId: "a".repeat(32), action: "click", selector: "#go", theme: { appearance: "light", variables: { "--bg": "#eeeeee" } } };
      const extensionSnapshot = await browser.execute("call-1", snapshotArgs);
      const mcpSnapshot = (await mcp.call("tools/call", { name: "browser_action", arguments: snapshotArgs })).result as ToolResult;
      const extensionClick = await browser.execute("call-2", clickArgs);
      const mcpClick = (await mcp.call("tools/call", { name: "browser_action", arguments: clickArgs })).result as ToolResult;
      expect(seen).toEqual([
        { tool: "browser_action", args: snapshotArgs },
        { tool: "browser_action", args: snapshotArgs },
        { tool: "browser_action", args: clickArgs },
        { tool: "browser_action", args: clickArgs },
      ]);
      expect(textOf(mcpSnapshot)).toBe(textOf(extensionSnapshot));
      expect(mcpSnapshot.isError === true).toBe(extensionSnapshot.isError === true);
      expect(textOf(mcpClick)).toBe(textOf(extensionClick));
      expect(mcpClick.isError === true).toBe(extensionClick.isError === true);
    } finally {
      mcp.stop();
      endpoint.close();
      rmSync(directory, { recursive: true, force: true });
    }
  });
});
