// Group 10: the limits and first-frame behaviours the audit found uncontracted —
// the boot theme a stored scheme paints, guest link and history caps, a replayed
// retry with reordered JSON keys, the terminal's answer shape and its caps, and a
// remote device that may not lock itself out of the settings.
import { mkdtempSync, writeFileSync } from "node:fs";
import { networkInterfaces } from "node:os";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { launchServer, type ContractTarget } from "../../scripts/contract/launch.mjs";
import { client, CookieJar, send, stream } from "../../scripts/contract/http.mjs";
import { cover } from "./support.js";

const project = mkdtempSync(path.join(tmpdir(), "awui-contract-project-"));
const themeFile = path.join(mkdtempSync(path.join(tmpdir(), "awui-contract-theme-")), "theme.yml");
writeFileSync(
  themeFile,
  [
    'system: "base16"',
    'name: "Contract Dark"',
    'variant: "dark"',
    "palette:",
    ...Array.from({ length: 16 }, (_, i) => `  base0${i.toString(16).toUpperCase()}: "1d2021"`).map((line, i) => (i === 0 ? '  base00: "101010"' : i === 5 ? '  base05: "eeeeee"' : line)),
  ].join("\n"),
);
const extra: ContractTarget[] = [];
afterAll(async () => {
  await Promise.all(extra.splice(0).map((t) => t.stop()));
});
const nonLoopbackIp = Object.values(networkInterfaces()).flatMap((list) => list ?? []).find((a) => a.family === "IPv4" && !a.internal)?.address;

describe("boot theme", () => {
  let themed: ContractTarget;
  beforeAll(async () => {
    themed = await launchServer({ env: { WORKSPACE_ROOTS: project, THEME_FILE: themeFile } });
    extra.push(themed);
  });

  it("paints a stored scheme on the first frame and serves its stylesheet", async () => {
    const res = await send(themed.baseUrl, "/");
    expect(res.status).toBe(200);
    expect(res.text).toContain('data-theme="dark"');
    expect(res.text).toContain('data-scheme="1"');
    const href = /href="(\/theme\.css\?h=[^"]+)"/.exec(res.text)?.[1] ?? "";
    expect(href).not.toBe("");
    const css = await send(themed.baseUrl, href);
    expect(css.status).toBe(200);
    expect(String(css.headers["content-type"])).toMatch(/text\/css/);
    expect(css.text).toContain("--bg:");
    cover("GET", "/theme.css");
  });
});

describe("guests and idempotency", () => {
  let local: ContractTarget;
  beforeAll(async () => {
    local = await launchServer({ env: { WORKSPACE_ROOTS: project } });
    extra.push(local);
    const api = client(local.baseUrl);
    const workspaceId = (await api.post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
    const chat = (await api.post("/api/chats", { harnessId: "fake", workspaceId })).json<{ chatId: string; sessionId: string }>();
    await api.post(`/api/chats/${chat.chatId}/messages`, { text: "x".repeat(20_000) });
    for (let i = 0; i < 200; i++) {
      if ((await api.get(`/api/chats/${chat.chatId}`)).json<{ status: string }>().status === "idle") break;
      await new Promise((r) => setTimeout(r, 50));
    }
    const nativeId = chat.sessionId.split(":")[1] ?? "";
    const jar = new CookieJar();
    const first = await api.post(`/api/guests/fake/${encodeURIComponent(nativeId)}`, { workspaceId });
    const token = first.json<{ url: string }>().url.split("/").at(-1) ?? "";
    await client(local.baseUrl, jar).post("/api/guests/redeem", { token });
    // One browser redeeming its own link again keeps working.
    const again = await client(local.baseUrl, jar).post("/api/guests/redeem", { token });
    expect(again.status).toBe(200);
    const history = await client(local.baseUrl, jar).get("/api/guest/history");
    const answer = history.json<{ history: Array<{ kind: string; text: string }> }>().history.find((item) => item.kind === "assistant");
    expect(answer?.text.length).toBe(16_384);
    cover("POST", "/api/guests/redeem");
    cover("GET", "/api/guest/history");
  });

  it("caps live links at 32", async () => {
    const api = client(local.baseUrl);
    const workspaceId = (await api.post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
    const chat = (await api.post("/api/chats", { harnessId: "fake", workspaceId })).json<{ sessionId: string }>();
    const nativeId = chat.sessionId.split(":")[1] ?? "";
    let last = await api.post(`/api/guests/fake/${encodeURIComponent(nativeId)}`, { workspaceId });
    for (let i = 0; i < 40 && last.status === 200; i++) last = await api.post(`/api/guests/fake/${encodeURIComponent(nativeId)}`, { workspaceId });
    expect(last.status).toBe(429);
    expect(last.json<{ code: string }>().code).toBe("guest_limit");
  });

  it("refuses a retry whose JSON keys are in another order", async () => {
    // The TypeScript server hashes its parsed body with JSON.stringify, which keeps
    // each key's own order: a reordered body is a different request (422), not a replay.
    const api = client(local.baseUrl);
    const first = await api.post("/api/presence", { clientId: "ordered", visible: true, focused: false }, { headers: { "Idempotency-Key": "contract.reordered" } });
    expect(first.status).toBe(200);
    const again = await api.post("/api/presence", { focused: false, visible: true, clientId: "ordered" }, { headers: { "Idempotency-Key": "contract.reordered" } });
    expect(again.status).toBe(422);
    expect(again.json<{ code: string }>().code).toBe("idempotency_key_reused");
  });
});

describe("terminal shape and caps", () => {
  let local: ContractTarget;
  let workspaceId = "";
  beforeAll(async () => {
    local = await launchServer({ env: { WORKSPACE_ROOTS: project } });
    extra.push(local);
    workspaceId = (await client(local.baseUrl).post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
  });

  it("answers a created shell with its id and creation time", async () => {
    const res = await client(local.baseUrl).post(`/api/workspaces/${workspaceId}/terminal`, { cols: 80, rows: 24 });
    expect(res.status).toBe(201);
    const body = res.json<{ id: string; createdAt: number }>();
    expect(body.id.length).toBeGreaterThan(8);
    expect(typeof body.createdAt).toBe("number");
  });

  it("refuses a sixth live shell and a write past the schema's cap", async () => {
    const api = client(local.baseUrl);
    const made = [];
    for (let i = 0; i < 5; i++) made.push((await api.post(`/api/workspaces/${workspaceId}/terminal`, { cols: 80, rows: 24 })).json<{ id: string }>().id);
    const sixth = await api.post(`/api/workspaces/${workspaceId}/terminal`, { cols: 80, rows: 24 });
    expect(sixth.status).toBe(409);
    expect(sixth.json<{ code: string }>().code).toBe("terminal_limit");
    const write = await api.post(`/api/workspaces/${workspaceId}/terminal/${made[0]}/write`, { data: "x".repeat(16_385) });
    expect(write.status).toBe(400);
    expect(write.json<{ code: string }>().code).toBe("invalid_request");
    await api.delete(`/api/workspaces/${workspaceId}/terminal/${made[0]}`);
    cover("POST", "/api/workspaces/:id/terminal");
  });
});

describe("a remote device and the settings", () => {
  it("refuses a schema error, and an overridden host cannot lock it out", async () => {
    if (!nonLoopbackIp) return;
    const target = await launchServer({ host: "0.0.0.0", env: { AUTH_USERNAME: "contract-user", AUTH_PASSWORD: "correct horse battery staple" } });
    extra.push(target);
    const jar = new CookieJar();
    const base = `http://${nonLoopbackIp}:${target.port}`;
    const host = `${nonLoopbackIp}:${target.port}`;
    const login = await client(base, jar).post("/api/login", { username: "contract-user", password: "correct horse battery staple" }, { headers: { Host: host } });
    expect(login.status).toBe(200);
    // HOST is an environment override here, so the saved value cannot take effect and
    // the server allows the save (its lockout check only judges a value that would apply).
    const saved = await client(base, jar).put("/api/settings", { host: "127.0.0.1" }, { headers: { Host: host } });
    expect(saved.status).toBe(200);
    const bad = await client(base, jar).put("/api/settings", { port: "x" }, { headers: { Host: host } });
    expect(bad.status).toBe(400);
    expect(bad.json<{ code: string }>().code).toBe("invalid_request");
    cover("PUT", "/api/settings");
  });
});

describe("the overview stream", () => {
  it("carries a chat's row when it is created while a tab is subscribed", async () => {
    const local = await launchServer({ env: { WORKSPACE_ROOTS: project }, heartbeatMs: 150 });
    extra.push(local);
    const api = client(local.baseUrl);
    const workspaceId = (await api.post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
    const timer = setTimeout(() => void api.post("/api/chats", { harnessId: "fake", workspaceId }).catch(() => undefined), 150);
    const res = await stream(local.baseUrl, "/api/overview/events", {
      headers: { Accept: "text/event-stream" },
      timeout: 4_000,
      maxEvents: 20,
      onEvent: (e) => {
        if (e.event !== "chat") return undefined;
        const type = (JSON.parse(e.data) as { type: string }).type;
        return type === "session" ? "stop" : undefined;
      },
    });
    clearTimeout(timer);
    expect(res.status).toBe(200);
    const rows = res.events.filter((e) => e.event === "chat").map((e) => JSON.parse(e.data) as { type: string; liveChatId?: string });
    expect(rows.some((row) => row.type === "session" && typeof row.liveChatId === "string")).toBe(true);
    cover("GET", "/api/overview/events");
  });
});
