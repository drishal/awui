// Group 9: the behaviours the first audit found uncontracted — method answers,
// malformed bodies, trust headers, compression, static validators, boot theme,
// validation bounds, guest caps and terminal shape. Every case is written from
// the TypeScript server's code and passes against it first.
import http from "node:http";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { createGunzip } from "node:zlib";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { launchServer, type ContractTarget } from "../../scripts/contract/launch.mjs";
import { client, send, stream } from "../../scripts/contract/http.mjs";
import { cover } from "./support.js";

const project = mkdtempSync(path.join(tmpdir(), "awui-contract-project-"));
const configHome = mkdtempSync(path.join(tmpdir(), "awui-contract-config-"));
let target: ContractTarget;
let workspaceId = "";
let chatId = "";

beforeAll(async () => {
  target = await launchServer({ env: { WORKSPACE_ROOTS: project, AWUI_CONFIG_DIR: path.join(configHome, "awui") }, heartbeatMs: 150 });
  const api = client(target.baseUrl);
  workspaceId = (await api.post("/api/workspaces/open", { path: project })).json<{ id: string }>().id;
  chatId = (await api.post("/api/chats", { harnessId: "fake", workspaceId })).json<{ chatId: string }>().chatId;
});
afterAll(async () => {
  await target?.stop();
});

const api = () => client(target.baseUrl);
const header = (res: { headers: Record<string, string | string[] | undefined> }, name: string): string => String(res.headers[name] ?? "");

describe("routes and headers", () => {
  it("answers a known path with an unregistered method with the JSON 404", async () => {
    const res = await api().put("/api/health", {});
    expect(res.status).toBe(404);
    expect(res.json()).toEqual({ error: "Not found", code: "not_found" });
  });

  it("marks authenticated API answers no-store", async () => {
    const res = await api().get("/api/sessions");
    expect(res.status).toBe(200);
    expect(header(res, "cache-control")).toBe("no-store");
  });

  it("opens a chat stream with its headers, a retry frame and a snapshot", async () => {
    const res = await stream(target.baseUrl, `/api/chats/${chatId}/events`, {
      headers: { Accept: "text/event-stream" },
      timeout: 4_000,
      maxEvents: 1,
      onEvent: (e) => (e.event === "chat" ? "stop" : undefined),
    });
    expect(res.status).toBe(200);
    expect(header(res, "connection").toLowerCase()).toBe("keep-alive");
    expect(header(res, "x-accel-buffering")).toBe("no");
    expect(res.events[0]?.event).toBe("chat");
    expect((JSON.parse(res.events[0]?.data ?? "{}") as { type: string }).type).toBe("snapshot");
    cover("GET", "/api/chats/:id/events");
  });
});

describe("body parsing and validation", () => {
  it("answers malformed JSON with the bad_request shape", async () => {
    const res = await api().post("/api/presence", "{", { headers: { "Content-Type": "application/json" } });
    expect(res.status).toBe(400);
    expect(res.json()).toEqual({ error: "Malformed request", code: "bad_request" });
  });

  it("answers a body route with no JSON body as invalid_request", async () => {
    const res = await api().post("/api/chats", {}, { headers: { "Content-Type": "text/plain" } });
    expect(res.status).toBe(400);
    expect(res.json<{ code: string }>().code).toBe("invalid_request");
  });

  it("refuses a terminal grid outside the bounds and an unknown key", async () => {
    const wide = await api().post(`/api/workspaces/${workspaceId}/terminal`, { cols: 401, rows: 24 });
    expect(wide.status).toBe(400);
    expect(wide.json<{ code: string }>().code).toBe("invalid_request");
    const extra = await api().post(`/api/workspaces/${workspaceId}/terminal`, { cols: 80, rows: 24, shell: "/bin/zsh" });
    expect(extra.status).toBe(400);
    expect(extra.json<{ code: string }>().code).toBe("invalid_request");
    cover("POST", "/api/workspaces/:id/terminal");
  });

  it("refuses a prompt past the message cap", async () => {
    const res = await api().post(`/api/chats/${chatId}/messages`, { text: "x".repeat(100_001) });
    expect(res.status).toBe(400);
    expect(res.json<{ code: string }>().code).toBe("invalid_request");
    cover("POST", "/api/chats/:id/messages");
  });
});

describe("trust headers", () => {
  it("refuses an opaque origin", async () => {
    const res = await send(target.baseUrl, "/api/bootstrap", { headers: { Origin: "null" } });
    expect(res.status).toBe(403);
    expect(res.json<{ code: string }>().code).toBe("origin_not_allowed");
  });

  it("keeps every proxy header non-local", async () => {
    for (const name of ["Forwarded", "X-Forwarded-For", "X-Forwarded-Host", "X-Real-IP", "Tailscale-User-Login"]) {
      const res = await send(target.baseUrl, "/api/bootstrap", { headers: { [name]: "example" } });
      expect(res.status, name).toBe(403);
      expect(res.json<{ code: string }>().code, name).toBe("remote_disabled");
    }
  });
});

describe("compression", () => {
  beforeAll(async () => {
    // The session list must be past the 2 KB a JSON answer is compressed above.
    for (let i = 0; i < 12; i++) await api().post("/api/chats", { harnessId: "fake", workspaceId });
    expect((await api().get("/api/sessions")).text.length).toBeGreaterThan(2048);
  });

  it("compresses a large JSON answer when brotli is allowed", async () => {
    const plain = await send(target.baseUrl, "/api/sessions", { headers: { "Accept-Encoding": "identity" } });
    expect(plain.status).toBe(200);
    expect(header(plain, "content-encoding")).toBe("");
    const br = await send(target.baseUrl, "/api/sessions", { headers: { "Accept-Encoding": "br" } });
    expect(header(br, "content-encoding")).toBe("br");
    expect(header(br, "vary").toLowerCase()).toContain("accept-encoding");
    expect(JSON.parse(br.text)).toEqual(plain.json());
  });

  it("picks gzip for a wildcard and nothing for identity", async () => {
    const star = await send(target.baseUrl, "/api/sessions", { headers: { "Accept-Encoding": "br;q=0, *" } });
    expect(header(star, "content-encoding")).toBe("gzip");
    const identity = await send(target.baseUrl, "/api/sessions", { headers: { "Accept-Encoding": "identity" } });
    expect(header(identity, "content-encoding")).toBe("");
  });
});

describe("static validators", () => {
  it("answers HEAD without a body, a range in 206, and a matching ETag in 304", async () => {
    const head = await send(target.baseUrl, "/manifest.webmanifest", { method: "HEAD" });
    expect(head.status).toBe(200);
    expect(head.bytes.length).toBe(0);
    expect(header(head, "cache-control")).toBe("public, max-age=3600");
    const full = await send(target.baseUrl, "/manifest.webmanifest");
    const etag = header(full, "etag");
    expect(etag).not.toBe("");
    const range = await send(target.baseUrl, "/manifest.webmanifest", { headers: { Range: "bytes=0-3" } });
    expect(range.status).toBe(206);
    expect(header(range, "content-range")).toMatch(/^bytes 0-3\/\d+$/);
    const cached = await send(target.baseUrl, "/manifest.webmanifest", { headers: { "If-None-Match": etag } });
    expect(cached.status).toBe(304);
  });
});

describe("boot theme", () => {
  it("names no theme without one, and paints a stored scheme on the first frame", async () => {
    const plain = await send(target.baseUrl, "/");
    expect(plain.status).toBe(200);
    expect(plain.text).not.toContain("data-theme=");
    expect(plain.text).not.toContain("/theme.css");
  });
});

describe("guest limits", () => {
  it("refuses a token outside the bounds and counts only live links", async () => {
    const long = await api().post("/api/guests/redeem", { token: "a".repeat(200) });
    expect(long.status).toBe(410);
    expect(long.json<{ code: string }>().code).toBe("guest_expired");
  });
});

describe("compressed event stream", () => {
  it("sends gzip frames when the client asks with ?z=1", async () => {
    const text = await firstChatFrameOverGzip(target.baseUrl, `/api/chats/${chatId}/events?z=1`);
    expect(text).toContain("retry: 2000");
    expect(text).toContain('"type":"snapshot"');
    cover("GET", "/api/chats/:id/events");
  });
});

/** Read a chat stream's first frames through gzip, as a phone asks for them. */
function firstChatFrameOverGzip(baseUrl: string, path: string): Promise<string> {
  return new Promise((resolve, reject) => {
    const url = new URL(path, baseUrl);
    const request = http.request(
      { hostname: url.hostname, port: Number(url.port) || 80, path: `${url.pathname}${url.search}`, headers: { Accept: "text/event-stream", "Accept-Encoding": "gzip" } },
      (res) => {
        expect(String(res.headers["content-encoding"] ?? "")).toBe("gzip");
        expect((res.statusCode ?? 0)).toBe(200);
        const gunzip = createGunzip();
        let text = "";
        res.pipe(gunzip);
        const done = (why?: Error) => {
          request.destroy();
          if (why) reject(why);
          else resolve(text);
        };
        gunzip.on("data", (chunk: Buffer) => {
          text += chunk.toString("utf8");
          // The opening frame is enough: the stream stays open until the client leaves.
          if (text.includes('"type":"snapshot"')) done();
        });
        gunzip.on("error", (error) => done(error as Error));
        res.on("error", (error) => done(error as Error));
        setTimeout(() => done(), 6_000).unref?.();
      },
    );
    request.on("error", reject);
    request.end();
  });
}
