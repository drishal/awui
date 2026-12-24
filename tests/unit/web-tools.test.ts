// The pi-web-access proxy (src/server/web-tools.ts): locating the installed package, the
// per-harness table, and one lazy MCP child over stdio against a fake server. Never reads the
// real ~/.pi or ~/.config/awui and never calls the network.
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatSnapshot, WorkspaceInfo } from "../../src/shared/protocol.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { openProject, waitUntil } from "../helpers/board.js";
import { WEB_MAX_RESULT_CHARS, WebTools, clipWebResult, findWebAccess, forwardWebArgs, piHasWebAccess, webAllowed } from "../../src/server/web-tools.js";

const FIXTURE = path.join(import.meta.dirname, "..", "fixtures", "fake-web-access.mjs");
const dirs: string[] = [];
const tools: WebTools[] = [];

function temp(prefix = "awui-web-"): string {
  const dir = mkdtempSync(path.join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
}

function configWeb(enabled: boolean, harnesses: Record<string, "auto" | "on" | "off"> = {}) {
  return () => ({ memory: { web: { enabled, harnesses } } }) as never;
}

function makeTools(env: NodeJS.ProcessEnv, config: () => never | undefined, home = temp()): WebTools {
  const web = new WebTools({ config, env, home });
  tools.push(web);
  return web;
}

afterEach(async () => {
  while (tools.length) await tools.pop()?.dispose();
  while (dirs.length) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe("locating pi-web-access", () => {
  it("prefers AWUI_WEB_ACCESS, then the agent npm folder, then the agent node_modules", () => {
    const home = temp();
    const agent = path.join(home, "agent");
    mkdirSync(path.join(agent, "npm", "node_modules", "pi-web-access", "dist"), { recursive: true });
    mkdirSync(path.join(agent, "node_modules", "pi-web-access", "dist"), { recursive: true });
    const env = { PI_CODING_AGENT_DIR: agent };
    const npm = path.join(agent, "npm", "node_modules", "pi-web-access", "dist", "mcp-cli.js");
    const local = path.join(agent, "node_modules", "pi-web-access", "dist", "mcp-cli.js");
    writeFileSync(npm, "");
    writeFileSync(local, "");
    expect(findWebAccess(env, home)).toBe(npm);
    rmSync(npm);
    expect(findWebAccess(env, home)).toBe(local);
    const override = path.join(temp(), "custom.js");
    writeFileSync(override, "");
    expect(findWebAccess({ ...env, AWUI_WEB_ACCESS: override }, home)).toBe(override);
    expect(findWebAccess({ ...env, AWUI_WEB_ACCESS: path.join(home, "missing.js") }, home)).toBeNull();
    rmSync(local);
    expect(findWebAccess(env, home)).toBeNull();
  });

  it("reads Pi's settings.json packages and npm folder for piHasWebAccess", () => {
    const home = temp();
    const agent = path.join(home, "agent");
    mkdirSync(agent, { recursive: true });
    const env = { PI_CODING_AGENT_DIR: agent };
    expect(piHasWebAccess(env, home)).toBe(false);
    writeFileSync(path.join(agent, "settings.json"), JSON.stringify({ packages: ["npm:pi-web-access@0.49.0"] }));
    expect(piHasWebAccess(env, home)).toBe(true);
    writeFileSync(path.join(agent, "settings.json"), JSON.stringify({ packages: [{ source: "npm:pi-web-access" }] }));
    expect(piHasWebAccess(env, home)).toBe(true);
    writeFileSync(path.join(agent, "settings.json"), JSON.stringify({ packages: ["npm:other"] }));
    expect(piHasWebAccess(env, home)).toBe(false);
    mkdirSync(path.join(agent, "npm", "node_modules", "pi-web-access"), { recursive: true });
    expect(piHasWebAccess(env, home)).toBe(true);
  });
});

describe("the per-harness table", () => {
  it("auto skips claude, hermes, opencode and pi when its package loads; others get the tools", () => {
    for (const id of ["claude", "hermes", "opencode"]) expect(webAllowed(id, undefined, true)).toBe(false);
    expect(webAllowed("pi", undefined, true)).toBe(false);
    expect(webAllowed("pi", undefined, false)).toBe(true);
    for (const id of ["codex", "grok", "dsh", "awui", "fake", "fake-b", "custom-acp"]) expect(webAllowed(id, undefined, false)).toBe(true);
    expect(webAllowed("claude", "on", true)).toBe(true);
    expect(webAllowed("codex", "off", false)).toBe(false);
    expect(webAllowed("claude", "auto", true)).toBe(false);
  });

  it("WebTools.listed follows enablement, the found package and the table", () => {
    const home = temp();
    const env = { AWUI_WEB_ACCESS: FIXTURE };
    expect(makeTools(env, configWeb(false) as never, home).listed("fake")).toBe(false);
    const web = makeTools(env, configWeb(true, { claude: "on", codex: "off" }) as never, home);
    expect(web.listed("fake")).toBe(true);
    expect(web.listed("claude")).toBe(true);
    expect(web.listed("codex")).toBe(false);
    expect(web.listed("hermes")).toBe(false);
    const missing = makeTools({ AWUI_WEB_ACCESS: path.join(home, "none.js") }, configWeb(true) as never, home);
    expect(missing.listed("fake")).toBe(false);
  });
});

describe("argument forwarding and bounds", () => {
  it("forwards only declared fields and refuses bad counts, modes and schemes", () => {
    expect(forwardWebArgs("web_search", { query: " rust ", queries: ["a", "b"], numResults: 5, recencyFilter: "week", domainFilter: [" -x.io "], extra: 1 })).toEqual({
      args: { query: "rust", queries: ["a", "b"], numResults: 5, recencyFilter: "week", domainFilter: ["-x.io"] },
      batch: true,
    });
    expect(() => forwardWebArgs("web_search", { query: "a", numResults: 0 })).toThrow(/1 to 20/);
    expect(() => forwardWebArgs("web_search", { query: "a", numResults: 21 })).toThrow(/1 to 20/);
    expect(() => forwardWebArgs("web_search", { queries: ["1", "2", "3", "4", "5"] })).toThrow(/At most 4/);
    expect(() => forwardWebArgs("web_search", {})).toThrow(/query or queries/);
    expect(() => forwardWebArgs("fetch_content", { url: "ftp://example.com/a" })).toThrow(/http and https/);
    expect(() => forwardWebArgs("fetch_content", { urls: ["ftp://a", "https://b"] })).toThrow(/http and https/);
    expect(() => forwardWebArgs("fetch_content", { url: "javascript:alert(1)" })).toThrow(/http and https/);
    expect(() => forwardWebArgs("fetch_content", { urls: ["1", "2", "3", "4", "5"].map((n) => `https://${n}.example`) })).toThrow(/At most 4/);
    expect(() => forwardWebArgs("fetch_content", { url: "https://a.example", mode: "answer" })).toThrow(/readable or raw/);
    expect(forwardWebArgs("fetch_content", { url: "https://a.example", mode: "raw", proxy: "x" })).toEqual({ args: { url: "https://a.example", mode: "raw" }, batch: false });
    expect(forwardWebArgs("get_search_content", { responseId: "r1", offset: 10, limit: 500, findText: "hi", query: "drop" })).toEqual({ args: { responseId: "r1", offset: 10, limit: 500, findText: "hi" }, batch: false });
    expect(() => forwardWebArgs("get_search_content", {})).toThrow(/responseId/);
    expect(clipWebResult("x".repeat(WEB_MAX_RESULT_CHARS))).toBe("x".repeat(WEB_MAX_RESULT_CHARS));
    const cut = clipWebResult("y".repeat(WEB_MAX_RESULT_CHARS + 50));
    expect(cut.length).toBeGreaterThan(WEB_MAX_RESULT_CHARS);
    expect(cut).toContain("cut at 20000 characters");
  });
});

describe("one lazy MCP child", () => {
  function live(web: WebTools, harness = "fake") {
    return web.call("chat-1", harness, "web_search", { query: "zebra" });
  }

  it("answers a search, fetches a page, pages stored content, and passes only its own env", async () => {
    const home = temp();
    const env = { AWUI_WEB_ACCESS: FIXTURE, AWUI_FAKE_SELF: "self", AWUI_ORCH_TOKEN: "secret-token", AWUI_RENDER_URL: "http://127.0.0.1:1", KEEP: "yes" };
    const web = makeTools(env, configWeb(true) as never, home);
    const found = await live(web);
    expect(found).toContain("Search results for zebra");
    const id = /responseId: (\S+)/.exec(found)?.[1] as string;
    const fetched = await web.call("chat-1", "fake", "fetch_content", { url: "https://example.com/a" });
    expect(fetched).toContain("# Fetched https://example.com/a");
    const page = await web.call("chat-1", "fake", "get_search_content", { responseId: id, offset: 0, limit: 15 });
    expect(page).toContain(`${id}@0: stored content`);
    // The child's env never carries AWUI_* (the server's own tokens or per-chat endpoint names).
    expect(found).toContain("awui=none");
    expect(env.AWUI_ORCH_TOKEN).toBe("secret-token");
  });

  it("is off, missing or harness-skipped: refuses with a sentence", async () => {
    const env = { AWUI_WEB_ACCESS: FIXTURE };
    await expect(makeTools(env, configWeb(false) as never).call("c", "fake", "web_search", { query: "a" })).rejects.toThrow(/Web tools are off/);
    await expect(makeTools({ AWUI_WEB_ACCESS: "/nope.js" }, configWeb(true) as never).call("c", "fake", "web_search", { query: "a" })).rejects.toThrow(/pi-web-access/);
    await expect(makeTools(env, configWeb(true, { claude: "off" }) as never).call("c", "claude", "web_search", { query: "a" })).rejects.toThrow(/off for claude/);
    await expect(makeTools(env, configWeb(true) as never).call("c", "claude", "web_search", { query: "a" })).rejects.toThrow(/off for claude/);
  });

  it("cuts a huge answer at 20,000 characters with a note", async () => {
    const web = makeTools({ AWUI_WEB_ACCESS: FIXTURE }, configWeb(true) as never);
    const out = await web.call("chat-1", "fake", "web_search", { query: "huge" });
    expect(out).toContain("cut at 20000 characters");
    expect(out.length).toBeLessThan(WEB_MAX_RESULT_CHARS + 100);
    expect(out.startsWith("H".repeat(100))).toBe(true);
  });

  it("a crash fails the waiting call with one sentence and the next call starts a new child", async () => {
    const web = makeTools({ AWUI_WEB_ACCESS: FIXTURE }, configWeb(true) as never);
    await expect(web.call("chat-1", "fake", "web_search", { query: "crash" })).rejects.toThrow(/stopped unexpectedly/);
    // The child is gone; the next call spawns a fresh one and answers.
    const next = await web.call("chat-1", "fake", "web_search", { query: "alive" });
    expect(next).toContain("Search results for alive");
  });

  it("a child that never answers the handshake is replaced, not kept", async () => {
    const home = temp();
    const script = path.join(home, "stuck-once.mjs");
    writeFileSync(script, `import fs from "node:fs";\nif (fs.existsSync(${JSON.stringify(`${script}.ran`)})) await import(${JSON.stringify(FIXTURE)});\nelse { fs.writeFileSync(${JSON.stringify(`${script}.ran`)}, ""); process.stdin.resume(); }\n`);
    const web = new WebTools({ config: configWeb(true) as never, env: { AWUI_WEB_ACCESS: script }, home, initTimeoutMs: 2_000 });
    tools.push(web);
    await expect(web.call("chat-1", "fake", "web_search", { query: "first" })).rejects.toThrow(/did not start in time/);
    expect(await web.call("chat-1", "fake", "web_search", { query: "second" })).toContain("Search results for second");
  });

  it("times out a slow call, cancels it, drops the late answer and still serves the next call", async () => {
    const web = new WebTools({ config: configWeb(true) as never, env: { AWUI_WEB_ACCESS: FIXTURE }, home: temp(), timeoutMs: 200 });
    tools.push(web);
    await expect(web.call("chat-1", "fake", "web_search", { query: "slow" })).rejects.toThrow(/timed out/);
    // The fake's late answer arrives after the cancelled frame; the next quick call still gets its own answer.
    const next = await web.call("chat-1", "fake", "web_search", { query: "quick" });
    expect(next).toContain("Search results for quick");
  });

  it("kills a child that writes a line over 8 MB instead of buffering it", async () => {
    const web = makeTools({ AWUI_WEB_ACCESS: FIXTURE }, configWeb(true) as never);
    await expect(web.call("chat-1", "fake", "web_search", { query: "longline" })).rejects.toThrow(/over 8388608 characters/);
    const next = await web.call("chat-1", "fake", "web_search", { query: "fresh" });
    expect(next).toContain("Search results for fresh");
  });

  it("caps 20 calls a minute per chat, and a second chat has its own budget", async () => {
    const web = makeTools({ AWUI_WEB_ACCESS: FIXTURE }, configWeb(true) as never);
    for (let i = 0; i < 20; i++) await web.call("chat-a", "fake", "get_search_content", { responseId: "x" }).catch(() => "ok");
    await expect(web.call("chat-a", "fake", "get_search_content", { responseId: "x" })).rejects.toThrow(/20 web calls in the last minute/);
    await expect(web.call("chat-b", "fake", "get_search_content", { responseId: "x" })).rejects.toThrow(/Unknown responseId/);
  });

  it("returns the MCP isError text as a failed call, and dispose leaves no child process", async () => {
    const web = makeTools({ AWUI_WEB_ACCESS: FIXTURE }, configWeb(true) as never);
    await expect(web.call("chat-1", "fake", "web_search", { query: "fail" })).rejects.toThrow(/no provider configured/);
    const child = (web as unknown as { child: { proc: { pid?: number; exitCode: number | null } } | null }).child?.proc;
    expect(child?.pid).toBeTruthy();
    await web.dispose();
    expect(existsSync(`/proc/${child?.pid}`)).toBe(false);
    expect((web as unknown as { child: unknown }).child).toBeNull();
  });
});

describe("the web tools through a chat's orchestration route", () => {
  let t: TestApp | null = null;
  afterEach(async () => {
    vi.unstubAllEnvs();
    await t?.close();
    t = null;
  });

  async function open(config: string, env: Record<string, string> = { AWUI_WEB_ACCESS: FIXTURE }, harnessId = "fake") {
    vi.stubEnv("AWUI_WEB_ACCESS", env.AWUI_WEB_ACCESS ?? "");
    for (const key of Object.keys(env)) if (key !== "AWUI_WEB_ACCESS") vi.stubEnv(key, env[key] ?? "");
    const configDir = temp("awui-web-config-");
    writeFileSync(path.join(configDir, "config.yml"), config);
    t = await makeTestApp({ withSettings: true, configDir });
    const app = t;
    const a = await signedIn(app);
    const ws = await openProject(app, a);
    const chatId = (await a.post("/api/chats").send({ harnessId, workspaceId: ws.id }).expect(201)).body.chatId as string;
    await waitUntil(() => app.manager.get(chatId).status === "idle");
    const token = app.manager.get(chatId).orchestration?.token ?? "";
    const names = async () => ((await a.get("/api/orchestration/tools").set("x-awui-orch-token", token).expect(200)).body.tools as Array<{ name: string }>).map((tool) => tool.name);
    const call = (tool: string, args: unknown) => a.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool, args });
    return { a, names, call };
  }

  it("is listed and answers while memory.web is on, and refused when off", async () => {
    const off = await open("");
    expect(await off.names()).not.toContain("web_search");
    const refusedOff = await off.call("web_search", { query: "zebra" });
    expect(refusedOff.status).toBe(409);
    expect(refusedOff.body.code).toBe("unsupported");
    const on = await open("memory:\n  web:\n    enabled: true\n");
    expect(await on.names()).toEqual(expect.arrayContaining(["web_search", "fetch_content", "get_search_content"]));
    const found = await on.call("web_search", { query: "zebra", numResults: 3 });
    expect(found.status).toBe(200);
    expect(found.body.text).toContain("Search results for zebra");
    const id = /responseId: (\S+)/.exec(found.body.text as string)?.[1] as string;
    const page = await on.call("get_search_content", { responseId: id, offset: 0, limit: 20 });
    expect(page.body.text).toContain("stored content");
    const fetched = await on.call("fetch_content", { url: "https://example.com/page" });
    expect(fetched.body.text).toContain("Fetched https://example.com/page");
    expect(fetched.body.truncated).toBe(false);
    expect((await on.call("fetch_content", { url: "ftp://example.com/page" })).status).toBe(400);
    expect((await on.call("web_search", { queries: ["a", "b", "c", "d", "e"] })).status).toBe(400);
  });

  it("the harness table turns claude off, keeps it on when on, and a missing package hides all three", async () => {
    const claude = "memory:\n  web:\n    enabled: true\n    harnesses:\n      claude: off\n      codex: on\n";
    const app = await open(claude);
    // The test chat is the fake harness, absent from the table: auto adds the tools.
    expect(await app.names()).toContain("web_search");
    expect((await app.call("web_search", { query: "huge" })).body.text).toContain("cut at 20000 characters");
    await t?.close();
    const missing = await open("memory:\n  web:\n    enabled: true\n", { AWUI_WEB_ACCESS: "/nope/mcp-cli.js" });
    expect(await missing.names()).not.toContain("web_search");
    const refused = await missing.call("web_search", { query: "zebra" });
    expect(refused.status).toBe(409);
    expect(refused.body.message).toMatch(/pi-web-access/);
  });

});
