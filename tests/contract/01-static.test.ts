// Group 1: health, endpoint publication, the static web shell and its cache
// rules, boot theme, and the 404 shape. These are the first bytes any client
// sees, so they are checked before the stateful routes.
import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { launchServer, type ContractTarget } from "../../scripts/contract/launch.mjs";
import { client, send } from "../../scripts/contract/http.mjs";
import { cover } from "./support.js";

let target: ContractTarget;
beforeAll(async () => {
  target = await launchServer();
});
afterAll(async () => {
  await target?.stop();
});

const api = () => client(target.baseUrl);
const header = (res: { headers: Record<string, string | string[] | undefined> }, name: string): string => String(res.headers[name] ?? "");

describe("health and endpoint", () => {
  it("answers /api/health without a session and names the build", async () => {
    const res = await api().get("/api/health");
    expect(res.status).toBe(200);
    expect(res.headers["content-type"]).toMatch(/application\/json/);
    const body = res.json<{ ok: boolean; build: string; pressure: { state: string } }>();
    expect(body.ok).toBe(true);
    expect(typeof body.build).toBe("string");
    expect(body.build.length).toBeGreaterThan(0);
    expect(body.pressure.state).toBeTruthy();
    cover("GET", "/api/health");
  });

  it("publishes server.json in the state folder with port, host and pid", async () => {
    if (target.external) return;
    const file = path.join(target.stateDir as string, "server.json");
    const parsed = JSON.parse(readFileSync(file, "utf8")) as { port: number; host: string; pid: number };
    expect(parsed.port).toBe(target.port);
    expect(["127.0.0.1", "0.0.0.0"]).toContain(parsed.host);
    expect(Number.isInteger(parsed.pid)).toBe(true);
    expect(parsed.pid).toBeGreaterThan(0);
  });
});

describe("static web", () => {
  it("serves / and /index.html as no-store HTML with the app CSP", async () => {
    for (const route of ["/", "/index.html"]) {
      const res = await api().get(route);
      expect(res.status).toBe(200);
      expect(header(res, "content-type")).toMatch(/text\/html/);
      expect(header(res, "cache-control")).toBe("no-store");
      expect(header(res, "content-security-policy")).toContain("default-src 'self'");
      expect(res.text).toContain("<html");
      cover("GET", route);
    }
  });

  it("answers hashed /assets/* as immutable and negotiates brotli then gzip", async () => {
    const assets = readdirSync(path.join(import.meta.dirname, "../../dist/web/assets"));
    const asset = assets.find((name) => name.endsWith(".js") && !name.endsWith(".map"));
    expect(asset).toBeTruthy();
    const url = `/assets/${asset}`;
    const plain = await send(target.baseUrl, url, { headers: { "Accept-Encoding": "identity" }, raw: true });
    expect(plain.status).toBe(200);
    expect(header(plain, "cache-control")).toBe("public, max-age=31536000, immutable");
    expect(header(plain, "content-encoding")).toBe("");
    const br = await send(target.baseUrl, url, { headers: { "Accept-Encoding": "br;q=1, gzip;q=0.5" }, raw: true });
    expect(br.status).toBe(200);
    expect(header(br, "content-encoding")).toBe("br");
    expect(header(br, "vary")).toMatch(/accept-encoding/i);
    expect(br.bytes.length).toBeLessThan(plain.bytes.length);
    const gzip = await send(target.baseUrl, url, { headers: { "Accept-Encoding": "br;q=0, gzip;q=1" }, raw: true });
    expect(header(gzip, "content-encoding")).toBe("gzip");
    const refused = await send(target.baseUrl, url, { headers: { "Accept-Encoding": "br;q=0, gzip;q=0" }, raw: true });
    expect(header(refused, "content-encoding")).toBe("");
  });

  it("keeps the service worker uncached", async () => {
    const res = await api().get("/sw.js");
    expect(res.status).toBe(200);
    expect(header(res, "cache-control")).toBe("no-store");
  });

  it("answers /theme.css with 404 when the server has no stored scheme", async () => {
    const res = await api().get("/theme.css");
    expect(res.status).toBe(404);
    expect(header(res, "content-type")).toMatch(/text\/plain/);
    cover("GET", "/theme.css");
  });

  it("answers an unknown /api path with the JSON not_found shape", async () => {
    const res = await api().get("/api/definitely-not-a-route");
    expect(res.status).toBe(404);
    expect(res.json()).toEqual({ error: "Not found", code: "not_found" });
  });
});
