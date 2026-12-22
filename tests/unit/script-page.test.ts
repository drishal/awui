// A page rendered from inside a codemode script: Pi gives the inner call no row and never stores its result, so
// the script's row must take the page live, and a reopened chat must find it in awui's own session entry.
import { readFileSync } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Chat } from "../../src/server/chats/chat.js";
import { historyToItems, normalizeAgentEvent } from "../../src/server/harness/agent-events.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { scriptPage } from "../../src/server/harness/render-token.js";
import { branchMessagesOfEntries } from "../../src/server/harness/session-files.js";
import type { ToolItem } from "../../src/shared/protocol.js";

const page = { id: "0123456789abcdef0123456789abcdef", title: "Architecture", height: 400 };
const isTool = (item: { kind: string }): item is ToolItem => item.kind === "tool";

async function liveRow(toolName: string, isError: boolean): Promise<ToolItem | undefined> {
  const adapter = new FakeAdapter({ chunkDelayMs: 1 });
  const chat = await Chat.open("c1", adapter, { id: "w", path: "/tmp/proj", name: "proj" }, await adapter.openChat({ cwd: "/tmp/proj" }));
  for (const event of [
    { type: "tool_execution_start", toolCallId: "s1", toolName: "codemode", args: { code: "await tools.render_html({})" } },
    { type: "tool_execution_start", toolCallId: "s1/1", parentToolCallId: "s1", toolName, args: {} },
    { type: "tool_execution_end", toolCallId: "s1/1", parentToolCallId: "s1", toolName, isError, result: { content: [{ type: "text", text: "Rendered" }], details: { htmlRender: page } } },
    { type: "tool_execution_end", toolCallId: "s1", toolName: "codemode", isError: false, result: { content: [{ type: "text", text: "done" }], details: {} } },
  ]) for (const normalized of normalizeAgentEvent(event, "agent_settled")) chat.apply(normalized);
  const row = chat.snapshot().items.find(isTool);
  await chat.dispose("test");
  return row;
}

describe("a page rendered from inside a script", () => {
  it("shows on the script's row while the chat is live, and only a render call that worked can put one there", async () => {
    expect(await liveRow("render_html", false)).toMatchObject({ name: "codemode", status: "done", toolKind: "script", htmlRender: page });
    expect((await liveRow("render_html", true))?.htmlRender).toBeUndefined();
    expect((await liveRow("bash", false))?.htmlRender).toBeUndefined();
  });

  it("is still there when the session is read back, from the branch the chat is on", () => {
    const entries = readFileSync(path.join(import.meta.dirname, "../fixtures/pi-1.10/script-page.jsonl"), "utf8").trim().split("\n").map((line) => JSON.parse(line) as Record<string, unknown>).slice(1);
    const rows = historyToItems(branchMessagesOfEntries(entries), { entries, leafId: "f" }).filter(isTool);
    expect(rows.map((row) => [row.name, row.htmlRender])).toEqual([["codemode", page], ["bash", undefined]]);
  });
});

describe("a session from before the page entry", () => {
  const read = (inner: string, status: string) => historyToItems([
    { role: "assistant", content: [{ type: "toolCall", id: "s1", name: "codemode", arguments: { code: "return await tools.render_html({ html })" } }] },
    { role: "toolResult", toolCallId: "s1", content: [{ type: "text", text: "Script completed\nWall time 0.1 seconds\nOutput:\n" }, { type: "text", text: `Rendered\nawui-html-render: ${JSON.stringify(page)}` }], details: { calls: [{ id: "s1/1", name: inner, args: "{}", status }] } },
  ]).find(isTool)?.htmlRender;

  it("shows the page a script returned, only when its render call worked", () => {
    expect(read("render_html", "ok")).toEqual(page);
    expect(read("render_html", "error")).toBeUndefined();
    expect(read("bash", "ok")).toBeUndefined();
  });
});

describe("the extension", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.unstubAllEnvs();
  });

  it("records a script's page, refuses a second one, and leaves a direct call alone", async () => {
    vi.stubEnv("AWUI_RENDER_URL", "http://127.0.0.1:1/api/render");
    vi.stubEnv("AWUI_RENDER_TOKEN", "t");
    vi.stubEnv("AWUI_RENDER_TOOLS_FILE", path.join(import.meta.dirname, "../fixtures/pi-1.10/render-tools.json"));
    let ok = false;
    vi.stubGlobal("fetch", async () => new Response(JSON.stringify(ok ? { ok: true, text: "Rendered", data: { htmlRender: page } } : { ok: false, text: "html is empty" })));
    delete (globalThis as Record<symbol, unknown>)[Symbol.for("awui-render-html.loaded")];
    const entries: Array<Record<string, unknown>> = [];
    type Tool = { name: string; execute(id: string, params: Record<string, unknown>): Promise<{ isError?: boolean; content: Array<{ text: string }> }> };
    const tools: Tool[] = [];
    const { default: load } = (await import("../../extensions/render-html.js")) as unknown as { default: (pi: unknown) => void };
    load({ registerTool: (tool: Tool) => tools.push(tool), appendEntry: (customType: string, data: unknown) => entries.push({ type: "custom", customType, data }) });
    delete (globalThis as Record<symbol, unknown>)[Symbol.for("awui-render-html.loaded")];
    const render = tools[0] as Tool;
    // A refused page does not use up the script's one.
    expect((await render.execute("s1/1", {})).isError).toBe(true);
    ok = true;
    const both = await Promise.all([render.execute("s1/2", {}), render.execute("s1/3", {})]);
    expect(both.map((result) => result.isError === true)).toEqual([false, true]);
    expect(both[1]?.content[0]?.text).toContain("One script shows one page");
    expect((await render.execute("s2/1", {})).isError).toBeUndefined();
    expect((await render.execute("direct", {})).isError).toBeUndefined();
    // The name both sides spell must stay one name.
    expect(entries.map((entry) => scriptPage(entry))).toEqual([{ scriptCallId: "s1", page }, { scriptCallId: "s2", page }]);
  });
});
