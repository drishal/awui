// Cross-harness conformance: the one caller-derived tool catalogue is what actually reaches each
// harness's registration mechanism, not just the REST gateway. Real Pi/omp extension code and the real
// stdio MCP bridge run against one test server; OpenCode's per-chat server comes from its own builder.
import { spawn, type ChildProcess } from "node:child_process";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatSnapshot, WorkspaceInfo } from "../../src/shared/protocol.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { FakeAwuiAdapter } from "../../src/server/harness/fake-awui.js";
import { HermesAdapter } from "../../src/server/harness/hermes.js";
import { openCodeTools } from "../../src/server/harness/opencode-tools.js";
import { toolsForCaller, type OrchCallerKind } from "../../src/server/orchestration/tools.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { makeBot } from "../helpers/board.js";

let app: TestApp | null = null;
const children: ChildProcess[] = [];
const hermes = new HermesAdapter({ command: process.execPath });
afterEach(async () => {
  for (const child of children.splice(0)) child.kill();
  delete process.env.AWUI_ORCH_URL;
  delete process.env.AWUI_ORCH_TOKEN;
  delete (globalThis as Record<symbol, unknown>)[Symbol.for("awui-orchestrate.loaded")];
  await hermes.shutdown();
  app = null;
});

type AgentKind = Extract<OrchCallerKind, "normal" | "read-only-harness">;
type Agent = Awaited<ReturnType<typeof signedIn>>;

async function caller(kind: AgentKind): Promise<{ token: string; chatId: string; url: string }> {
  const awui = kind === "read-only-harness" ? new FakeAwuiAdapter() : null;
  app = await makeTestApp({ extraHarnesses: [...(awui ? [awui] : []), hermes] });
  const agent = await signedIn(app);
  const workspace = (await agent.post("/api/workspaces/open").send({ path: app.project })).body as WorkspaceInfo;
  const bot = awui ? await makeBot(agent, { harnessId: "awui", dispatcher: true }) : null;
  const chat = (await agent.post("/api/chats").send({ harnessId: bot?.harnessId ?? "fake", workspaceId: workspace.id, ...(bot ? { botId: bot.id } : {}) }).expect(201)).body as ChatSnapshot;
  const token = app.manager.get(chat.chatId).orchestration?.token;
  if (!token) throw new Error("test caller got no orchestration token");
  return { token, chatId: chat.chatId, url: `${app.manager.orchestration?.baseUrl}/api/orchestration` };
}

function endpoint(agent: Agent, token: string, body: Record<string, unknown>) {
  return agent.post("/api/orchestration/mcp").set("Authorization", `Bearer ${token}`).send(body);
}

/** The stdio bridge Grok and OpenCode start, plus DSH's fallback when its ACP cannot do HTTP. */
async function mcpNames(url: string, token: string): Promise<string[]> {
  const child = spawn(process.execPath, [path.join(import.meta.dirname, "..", "..", "extensions", "orchestrate-mcp.mjs")], { env: { ...process.env, AWUI_ORCH_URL: url, AWUI_ORCH_TOKEN: token }, stdio: ["pipe", "pipe", "pipe"] });
  children.push(child);
  return await new Promise<string[]>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("stdio MCP catalogue timed out")), 8_000);
    let output = "";
    child.stdout.on("data", (chunk: Buffer) => {
      output += chunk.toString();
      for (const line of output.split("\n")) {
        if (!line.trim()) continue;
        const message = JSON.parse(line) as { id?: number; result?: { tools?: Array<{ name: string }> }; error?: unknown };
        if (message.id !== 1) continue;
        clearTimeout(timer);
        if (message.error) reject(new Error(JSON.stringify(message.error)));
        else resolve((message.result?.tools ?? []).map((tool) => tool.name));
        return;
      }
    });
    child.once("error", (error) => {
      clearTimeout(timer);
      reject(error);
    });
    child.stdin.write('{"jsonrpc":"2.0","id":1,"method":"tools/list"}\n');
  });
}

async function extensionNames(url: string, token: string): Promise<string[]> {
  process.env.AWUI_ORCH_URL = url;
  process.env.AWUI_ORCH_TOKEN = token;
  const names: string[] = [];
  const extension = (await import("../../extensions/orchestrate.js")) as { default: (pi: { registerTool(tool: { name: string }): void }) => void };
  extension.default({ registerTool: (tool) => names.push(tool.name) });
  await vi.waitFor(() => {
    if (names.length === 0) throw new Error("extension has not received its catalogue");
  });
  return names;
}

describe.each([{ kind: "normal" as const }, { kind: "read-only-harness" as const }])("the served orchestration tools for a $kind caller", ({ kind }) => {
  it("matches caller access on Pi/omp, Claude/Codex/DSH HTTP MCP, Grok/OpenCode stdio, and omits Hermes", async () => {
    const { token, url } = await caller(kind);
    const agent = (await signedIn(app!));
    const expected = toolsForCaller(kind === "read-only-harness", undefined, false).map((tool) => tool.name);

    // Pi and omp's shared extension registers exactly this fetch's entries, without re-listing any tools.
    expect((await extensionNames(url, token)).sort()).toEqual([...expected].sort());

    // Claude Code, Codex and HTTP-capable DSH use this MCP endpoint mounted on the chat.
    const http = await endpoint(agent, token, { jsonrpc: "2.0", id: 1, method: "tools/list" });
    expect(http.body.result.tools.map((tool: { name: string }) => tool.name).sort()).toEqual([...expected].sort());

    // Grok passes the same script as an ACP stdio entry, and a non-HTTP DSH uses its fallback. These
    // are the actual bridge's responses to tools/list, not a fake list of adapter-declared tools.
    const stdio = await mcpNames(url, token);
    expect(stdio.sort()).toEqual([...expected].sort());

    const tools = openCodeTools({ AWUI_ORCH_URL: url, AWUI_ORCH_TOKEN: token });
    const server = tools?.servers.find((candidate) => candidate.name.startsWith("awui-o-"));
    expect(server?.config.command.at(-1)).toMatch(/orchestrate-mcp\.mjs$/);
    expect(server?.config.environment.AWUI_ORCH_TOKEN).toBe(token);
    expect(stdio.sort()).toEqual([...expected].sort());

    // Hermes has no per-chat endpoint: its actual spawn strips these four values from its child
    // gateway, even with toolEnv supplied. The unarmed bridge must therefore serve exactly no tools.
    expect(hermes).toBeDefined();
    const spawned = await hermes!.spawnSpec();
    for (const key of ["AWUI_ORCH_URL", "AWUI_ORCH_TOKEN", "AWUI_RENDER_URL", "AWUI_RENDER_TOKEN"]) expect(spawned.env[key]).toBeUndefined();
    expect(hermes.capabilities.supportsHtmlRender).toBe(false);
    expect(await mcpNames("", "")).toEqual([]);
    // Plain callers receive the same set through every transport (including an Awui dispatcher's earlier one).
    if (kind === "normal") expect(expected.length).toBeGreaterThan(0);
    else expect(expected).not.toContain("pr_create");
  });
});
