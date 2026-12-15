// The server-side render tool surface: GET /api/render/tools, POST
// /api/render/call and the render catalogue file written before each spawn.
// Both routes sit behind requireAuth and authenticate the chat's render token;
// the legacy /api/render and /api/render/action routes stay untouched.
import { readFileSync } from "node:fs";
import path from "node:path";
import request from "supertest";
import { afterEach, describe, expect, it } from "vitest";
import type { ChatSnapshot } from "../../src/shared/protocol.js";
import { HTML_RENDER_MAX_HEIGHT, HTML_RENDER_MIN_HEIGHT } from "../../src/shared/protocol.js";
import { RENDER_INSTRUCTIONS, RENDER_MARKER, RENDER_TOOLS } from "../../src/shared/render-tools.js";
import { splitRenderMarker } from "../../src/server/harness/render-token.js";
import { readHtmlRender, saveHtmlRender } from "../../src/server/html-render.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";

let app: TestApp | null = null;
afterEach(async () => {
  await app?.close();
  app = null;
});

async function setup(options: Parameters<typeof makeTestApp>[0] = {}) {
  app = await makeTestApp(options);
  const agent = await signedIn(app);
  const workspace = (await agent.post("/api/workspaces/open").send({ path: app.project })).body as { id: string };
  const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: workspace.id })).body as ChatSnapshot;
  const token = app.manager.get(chat.chatId).render?.token;
  if (!token) throw new Error("fake chat was given no render token");
  return { app, agent, workspace, chat, token };
}

const call = (agent: Awaited<ReturnType<typeof signedIn>>, token: string, body: unknown) =>
  agent.post("/api/render/call").set("x-awui-render-token", token).send(body as object);

describe("the render tool catalogue and call routes", () => {
  it("serves the catalogue to a live chat's render token and refuses missing, bad, guest and unauthenticated callers", async () => {
    const { app: t, agent, token } = await setup({ withPassword: true, allowedHosts: ["box.tail.ts.net"] });
    const listed = await agent.get("/api/render/tools").set("x-awui-render-token", token);
    expect(listed.status).toBe(200);
    expect(listed.body).toEqual({ tools: RENDER_TOOLS, instructions: RENDER_INSTRUCTIONS });

    const missing = await agent.get("/api/render/tools");
    expect(missing.status).toBe(403);
    expect(missing.body.code).toBe("bad_render_token");
    const bad = await agent.post("/api/render/call").set("x-awui-render-token", "0".repeat(32)).send({ tool: "render_html", args: { html: "<p>x</p>" } });
    expect(bad.status).toBe(403);
    expect(bad.body.code).toBe("bad_render_token");

    // A remote caller without a session is refused by requireAuth before the token check.
    const remote = await request(t.server).get("/api/render/tools").set("Host", "box.tail.ts.net").set("x-awui-render-token", token);
    expect(remote.status).toBe(401);
    expect(remote.body.code).toBe("unauthenticated");
    const remoteCall = await request(t.server).post("/api/render/call").set("Host", "box.tail.ts.net").set("x-awui-render-token", token).send({ tool: "render_html", args: { html: "<p>x</p>" } });
    expect(remoteCall.status).toBe(401);
    expect(remoteCall.body.code).toBe("unauthenticated");
  });

  it("stores render_html through the call route, clamps height, builds the marker line and keeps the old page route working", async () => {
    const { app: t, agent, chat, token } = await setup();
    const sent = await call(agent, token, { tool: "render_html", args: { html: "<!doctype html><h1>Hi</h1>", title: "  My Page  ", height: 5000 } });
    expect(sent.status).toBe(200);
    expect(sent.body.ok).toBe(true);
    const data = sent.body.data as { htmlRender: { id: string; title: string; height: number }; url: string };
    expect(data.htmlRender).toMatchObject({ title: "My Page", height: HTML_RENDER_MAX_HEIGHT });
    expect(data.htmlRender.id).toMatch(/^[0-9a-f]{32}$/);
    expect(data.url).toBe(`/api/chats/${chat.chatId}/html-render/${data.htmlRender.id}`);
    expect(sent.body.text).toContain(`\n${RENDER_MARKER} ${JSON.stringify(data.htmlRender)}`);
    expect(splitRenderMarker(sent.body.text).details?.htmlRender).toEqual(data.htmlRender);
    const stored = await readHtmlRender(t.stateDir, data.htmlRender.id);
    expect(stored).toContain("<h1>Hi</h1>");

    const defaults = await call(agent, token, { tool: "render_html", args: { html: "<p>default</p>" } });
    expect(defaults.status).toBe(200);
    expect((defaults.body.data as { htmlRender: { title: string; height: number } }).htmlRender).toMatchObject({ title: "HTML", height: 320 });
    expect(HTML_RENDER_MIN_HEIGHT).toBeLessThanOrEqual(320);

    const empty = await call(agent, token, { tool: "render_html", args: { html: "   " } });
    expect(empty.status).toBe(200);
    expect(empty.body).toEqual({ ok: false, code: "bad_render", text: "html is empty: pass a complete HTML document" });
    const oversized = await call(agent, token, { tool: "render_html", args: { html: "x".repeat(512 * 1024 + 1) } });
    expect(oversized.status).toBe(200);
    expect(oversized.body.ok).toBe(false);
    expect(oversized.body.code).toBe("bad_render");
    expect(oversized.body.text).toContain("the limit is 512 KB");

    // The legacy route is still served for this release.
    const legacy = await agent.post("/api/render").set("x-awui-render-token", token).send({ html: "<p>legacy</p>", title: "Legacy", height: 100 });
    expect(legacy.status).toBe(200);
    expect(legacy.body.id).toMatch(/^[0-9a-f]{32}$/);
  });

  it("runs browser_action through the call route with the strict schema and refuses a click carrying a theme", async () => {
    const { app: t, agent, chat, token } = await setup();
    const saved = await saveHtmlRender(t.stateDir, { html: "<!doctype html><p id='status'>Before</p>", title: "Call page", height: 240 });
    if (!saved) throw new Error("no stored page");
    const live = t.manager.get(chat.chatId);
    live.apply({ type: "tool_start", toolCallId: "call-1", name: "render_html", args: { html: "<p>x</p>", title: saved.title, height: saved.height } });
    live.apply({ type: "tool_end", toolCallId: "call-1", output: "published", isError: false, details: { htmlRender: { id: saved.id, title: saved.title, height: saved.height } } });

    const closed = await call(agent, token, { tool: "browser_action", args: { renderId: saved.id, action: "close" } });
    expect(closed.status).toBe(200);
    expect(closed.body.ok).toBe(true);
    expect(JSON.parse(closed.body.text)).toEqual({ renderId: saved.id, action: "close", elements: [], console: [] });
    expect(closed.body.data).toEqual(JSON.parse(closed.body.text));

    const clickTheme = await call(agent, token, {
      tool: "browser_action",
      args: { renderId: saved.id, action: "click", selector: "#status", theme: { appearance: "dark", variables: { "--bg": "#000000" } } },
    });
    expect(clickTheme.status).toBe(400);
    expect(clickTheme.body.code).toBe("invalid_request");

    const badTool = await call(agent, token, { tool: "not_a_render_tool", args: {} });
    expect(badTool.status).toBe(400);
    expect(badTool.body.code).toBe("invalid_request");
  });

  it("writes the render catalogue file before spawning and passes its path as AWUI_RENDER_TOOLS_FILE", async () => {
    const { app: t, token } = await setup();
    const opened = t.fake.opened.find((entry) => entry.toolEnv?.AWUI_RENDER_TOKEN === token);
    const file = opened?.toolEnv?.AWUI_RENDER_TOOLS_FILE;
    expect(file).toBe(path.join(t.stateDir, "render", "tools.json"));
    const document = JSON.parse(readFileSync(file as string, "utf8")) as { tools: unknown; instructions: string };
    expect(document).toEqual({ tools: RENDER_TOOLS, instructions: RENDER_INSTRUCTIONS });
  });
});
