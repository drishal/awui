// Compressed static assets: which encoding a client gets, that a text asset is sent compressed and
// decodes to the same bytes, and that anything else (an image, a client that refuses) is untouched.
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import request from "supertest";
import express from "express";
import http from "node:http";
import { createGunzip, gunzipSync, brotliDecompressSync } from "node:zlib";
import { compressApi, compressible, negotiate } from "../../src/server/compress.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";

/** supertest's parser for a binary body (it would otherwise leave an unknown type unread). */
const binary = (res: request.Response, done: (err: Error | null, body: Buffer) => void) => {
  const chunks: Buffer[] = [];
  res.on("data", (c: Buffer) => chunks.push(c));
  res.on("end", () => done(null, Buffer.concat(chunks)));
};

describe("negotiate", () => {
  it("prefers brotli, then gzip, and honours a refusal", () => {
    expect(negotiate("gzip, deflate, br")).toBe("br");
    expect(negotiate("gzip")).toBe("gzip");
    expect(negotiate("*")).toBe("gzip");
    expect(negotiate("br;q=0, gzip")).toBe("gzip");
    expect(negotiate("identity")).toBeNull();
    expect(negotiate(undefined)).toBeNull();
    expect(negotiate("gzip;q=0")).toBeNull();
  });
  it("compresses only text of some size", () => {
    expect(compressible("text/css; charset=utf-8", 5000)).toBe(true);
    expect(compressible("text/javascript; charset=utf-8", 5000)).toBe(true);
    expect(compressible("application/json; charset=utf-8", 5000)).toBe(true);
    expect(compressible("application/wasm", 5000)).toBe(true);
    expect(compressible("image/png", 5000)).toBe(false);
    expect(compressible("text/css", 100)).toBe(false);
  });
});

describe("static assets", () => {
  let web: string;
  let t: TestApp;
  const script = `export const x = ${JSON.stringify("awui ".repeat(2000))};\n`;
  // The magic number and version, then padding: a module the browser's instantiateStreaming would accept the type of.
  const wasm = Buffer.concat([Buffer.from([0, 0x61, 0x73, 0x6d, 1, 0, 0, 0]), Buffer.alloc(8000, 1)]);
  beforeEach(async () => {
    web = mkdtempSync(path.join(os.tmpdir(), "awui-web-"));
    mkdirSync(path.join(web, "assets"));
    writeFileSync(path.join(web, "index.html"), "<!doctype html><title>awui</title>");
    writeFileSync(path.join(web, "assets", "main-abc123.js"), script);
    writeFileSync(path.join(web, "assets", "tiny.js"), "x=1");
    writeFileSync(path.join(web, "icon.png"), Buffer.alloc(4000, 7));
    writeFileSync(path.join(web, "assets", "term-abc123.wasm"), wasm);
    t = await makeTestApp({ webDir: web });
  });
  afterEach(async () => {
    await t.close();
    rmSync(web, { recursive: true, force: true });
  });

  // The HTTP client decodes the body itself, so the encoding shows in the headers and the size on the wire.
  it("sends a hashed script as brotli, immutable, and it decodes to the file", async () => {
    const res = await request(t.server).get("/assets/main-abc123.js").set("Accept-Encoding", "br, gzip");
    expect(res.status).toBe(200);
    expect(res.headers["content-encoding"]).toBe("br");
    expect(res.headers["vary"]).toMatch(/Accept-Encoding/i);
    expect(res.headers["cache-control"]).toBe("public, max-age=31536000, immutable");
    expect(res.headers["content-type"]).toMatch(/javascript/);
    expect(Number(res.headers["content-length"])).toBeLessThan(script.length / 4);
    expect(res.text).toBe(script);
  });

  it("falls back to gzip for a client without brotli", async () => {
    const res = await request(t.server).get("/assets/main-abc123.js").set("Accept-Encoding", "gzip");
    expect(res.headers["content-encoding"]).toBe("gzip");
    expect(Number(res.headers["content-length"])).toBeLessThan(script.length / 4);
    expect(res.text).toBe(script);
  });

  it("sends the raw file to a client that accepts no encoding, and leaves small files and images alone", async () => {
    const raw = await request(t.server).get("/assets/main-abc123.js").set("Accept-Encoding", "identity");
    expect(raw.headers["content-encoding"]).toBeUndefined();
    expect(raw.text).toBe(script);
    const tiny = await request(t.server).get("/assets/tiny.js").set("Accept-Encoding", "br");
    expect(tiny.headers["content-encoding"]).toBeUndefined();
    expect(tiny.text).toBe("x=1");
    const png = await request(t.server).get("/icon.png").set("Accept-Encoding", "br");
    expect(png.headers["content-encoding"]).toBeUndefined();
    expect(png.headers["cache-control"]).toBe("public, max-age=3600");
  });

  // instantiateStreaming rejects a module served under any other type, so the type must survive compression.
  it("serves a wasm module as application/wasm, compressed or not, with its bytes intact", async () => {
    const br = await request(t.server).get("/assets/term-abc123.wasm").set("Accept-Encoding", "br").buffer(true).parse(binary);
    expect(br.headers["content-type"]).toBe("application/wasm");
    expect(br.headers["content-encoding"]).toBe("br");
    expect(Number(br.headers["content-length"])).toBeLessThan(wasm.length / 4);
    expect(Buffer.compare(br.body as Buffer, wasm)).toBe(0);
    const raw = await request(t.server).get("/assets/term-abc123.wasm").set("Accept-Encoding", "identity").buffer(true).parse(binary);
    expect(raw.headers["content-type"]).toBe("application/wasm");
    expect(raw.headers["content-encoding"]).toBeUndefined();
    expect(Buffer.compare(raw.body as Buffer, wasm)).toBe(0);
  });

  it("keeps index.html uncached and cannot be steered out of the folder", async () => {
    const index = await request(t.server).get("/");
    expect(index.headers["cache-control"]).toBe("no-store");
    const escape = await request(t.server).get("/assets/..%2f..%2fetc%2fpasswd").set("Accept-Encoding", "br");
    expect(escape.headers["content-encoding"]).toBeUndefined();
    expect(escape.text).not.toMatch(/root:/);
  });
});

describe("the binary's embedded bundle", () => {
  it("is compressed for a client that accepts it, uncached for the shell and immutable for hashed assets", async () => {
    const { embeddedHandler } = await import("../../src/server/static-web.js");
    const { default: express } = await import("express");
    const script = `export const y = ${JSON.stringify("awui ".repeat(2000))};\n`;
    const files = new Map([
      ["/index.html", { text: "<!doctype html><title>awui</title>", contentType: "text/html; charset=utf-8" }],
      ["/assets/main-xyz.js", { text: script, contentType: "text/javascript; charset=utf-8" }],
      ["/icon.png", { text: Buffer.alloc(4000, 3), contentType: "image/png" }],
      ["/assets/term-xyz.wasm", { text: Buffer.concat([Buffer.from([0, 0x61, 0x73, 0x6d, 1, 0, 0, 0]), Buffer.alloc(8000, 1)]), contentType: "application/wasm" }],
    ]);
    const app = express();
    app.get(/^\/(?!api\/).*/, embeddedHandler(files));
    const js = await request(app).get("/assets/main-xyz.js").set("Accept-Encoding", "br");
    expect(js.headers["content-encoding"]).toBe("br");
    expect(js.headers["cache-control"]).toBe("public, max-age=31536000, immutable");
    expect(Number(js.headers["content-length"])).toBeLessThan(script.length / 4);
    expect(js.text).toBe(script);
    const plain = await request(app).get("/assets/main-xyz.js").set("Accept-Encoding", "identity");
    expect(plain.headers["content-encoding"]).toBeUndefined();
    expect(plain.text).toBe(script);
    const shell = await request(app).get("/some/route");
    expect(shell.headers["cache-control"]).toBe("no-store");
    expect(shell.text).toContain("<title>awui</title>");
    const png = await request(app).get("/icon.png").set("Accept-Encoding", "br");
    expect(png.headers["content-encoding"]).toBeUndefined();
    const wasm = await request(app).get("/assets/term-xyz.wasm").set("Accept-Encoding", "br").buffer(true).parse(binary);
    expect(wasm.headers["content-type"]).toBe("application/wasm");
    expect(wasm.headers["content-encoding"]).toBe("br");
    expect(Number(wasm.headers["content-length"])).toBeLessThan(2000);
  });
});

describe("compressed API answers", () => {
  const big = { rows: Array.from({ length: 400 }, (_, i) => ({ id: i, text: "awui ".repeat(10) })) };
  const app = express();
  app.use(compressApi());
  app.get("/big", (_req, res) => void res.json(big));
  app.get("/small", (_req, res) => void res.json({ ok: true }));
  app.get("/text", (_req, res) => void res.type("text/plain").send("x".repeat(5000)));
  const server = http.createServer(app);
  let port = 0;
  beforeEach(async () => {
    await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
    port = (server.address() as { port: number }).port;
  });
  afterEach(async () => {
    await new Promise<void>((r) => server.close(() => r()));
  });
  function get(path: string, encoding?: string): Promise<{ headers: http.IncomingHttpHeaders; body: Buffer }> {
    return new Promise((resolve, reject) => {
      http
        .get({ host: "127.0.0.1", port, path, headers: encoding ? { "accept-encoding": encoding } : {} }, (res) => {
          const parts: Buffer[] = [];
          res.on("data", (c: Buffer) => parts.push(c));
          res.on("end", () => resolve({ headers: res.headers, body: Buffer.concat(parts) }));
        })
        .on("error", reject);
    });
  }

  it("sends a large JSON answer as brotli or gzip that decodes to the same JSON", async () => {
    const raw = JSON.stringify(big);
    const br = await get("/big", "br, gzip");
    expect(br.headers["content-encoding"]).toBe("br");
    expect(br.headers["vary"]).toMatch(/Accept-Encoding/i);
    expect(br.body.length).toBeLessThan(raw.length / 5);
    expect(brotliDecompressSync(br.body).toString()).toBe(raw);
    const gz = await get("/big", "gzip");
    expect(gz.headers["content-encoding"]).toBe("gzip");
    expect(gunzipSync(gz.body).toString()).toBe(raw);
  });

  it("leaves a small answer, a non-JSON answer, and a client that refuses alone", async () => {
    expect((await get("/small", "br")).headers["content-encoding"]).toBeUndefined();
    expect((await get("/text", "br")).headers["content-encoding"]).toBeUndefined();
    const plain = await get("/big");
    expect(plain.headers["content-encoding"]).toBeUndefined();
    expect(JSON.parse(plain.body.toString())).toEqual(big);
  });
});

describe("chat event stream", () => {
  let t: TestApp;
  beforeEach(async () => {
    t = await makeTestApp();
  });
  afterEach(async () => {
    await t.close();
  });

  async function open(query: string, encoding?: string) {
    const agent = await signedIn(t);
    const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string };
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as { chatId: string };
    return new Promise<{ headers: http.IncomingHttpHeaders; text: string }>((resolve, reject) => {
      const req = http.get({ host: "127.0.0.1", port: t.port, path: `/api/chats/${chat.chatId}/events${query}`, headers: encoding ? { "accept-encoding": encoding } : {} }, (res) => {
        const out = res.headers["content-encoding"] === "gzip" ? res.pipe(createGunzip()) : res;
        let text = "";
        out.setEncoding?.("utf8");
        out.on("data", (c: string) => {
          text += c;
          // The first frame is the snapshot: seeing it decoded before the stream ends proves each write is flushed.
          if (text.includes("event: chat")) {
            req.destroy();
            resolve({ headers: res.headers, text });
          }
        });
      });
      req.on("error", (e) => (e as NodeJS.ErrnoException).code === "ECONNRESET" ? undefined : reject(e));
    });
  }

  it("is gzipped, and flushed per event, only for a client that asks with z=1", async () => {
    const z = await open("?z=1", "gzip, br");
    expect(z.headers["content-encoding"]).toBe("gzip");
    expect(z.text).toMatch(/event: chat\ndata: \{"type":"snapshot"/);
  });

  it("stays plain without z=1 or without Accept-Encoding", async () => {
    const noFlag = await open("", "gzip");
    expect(noFlag.headers["content-encoding"]).toBeUndefined();
    expect(noFlag.text).toMatch(/event: chat/);
    const noEncoding = await open("?z=1");
    expect(noEncoding.headers["content-encoding"]).toBeUndefined();
  });
});
