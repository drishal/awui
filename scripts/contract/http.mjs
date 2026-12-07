// Small HTTP client for the contract suite. It uses node:http on purpose:
// fetch refuses to send a custom Host header, and Host is what the server uses
// to tell a LAN address from loopback. Every case drives a real socket.
import http from "node:http";
import { StringDecoder } from "node:string_decoder";
import { brotliDecompressSync, gunzipSync, inflateSync } from "node:zlib";

const MAX_BYTES = 8 * 1024 * 1024;

export function urlOf(baseUrl, path) {
  return new URL(path.startsWith("http") ? path : `${baseUrl.replace(/\/$/, "")}${path.startsWith("/") ? "" : "/"}${path}`);
}

/** One request, body collected. `raw: true` keeps bytes; `accept` can ask for compression. */
export function send(baseUrl, path, options = {}) {
  const { method = "GET", headers = {}, body, timeout = 15_000, maxBytes = MAX_BYTES, raw = false } = options;
  const url = urlOf(baseUrl, path);
  const payload = body === undefined ? null : typeof body === "string" || Buffer.isBuffer(body) ? body : JSON.stringify(body);
  const requestHeaders = { ...headers };
  if (payload !== null && body !== undefined && typeof body !== "string" && !Buffer.isBuffer(body) && requestHeaders["Content-Type"] === undefined && requestHeaders["content-type"] === undefined) requestHeaders["Content-Type"] = "application/json";
  if (payload !== null) requestHeaders["Content-Length"] = Buffer.byteLength(payload);
  return new Promise((resolve, reject) => {
    let replyStarted = false;
    const req = http.request({ hostname: url.hostname, port: Number(url.port) || 80, path: `${url.pathname}${url.search}`, method, headers: requestHeaders }, (res) => {
      replyStarted = true;
      const chunks = [];
      let size = 0;
      let done = false;
      const finish = () => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        const buffer = Buffer.concat(chunks);
        const reply = {
          status: res.statusCode ?? 0,
          headers: res.headers,
          rawHeaders: res.rawHeaders,
          bytes: buffer,
          text: buffer.toString("utf8"),
          json() {
            return JSON.parse(this.text);
          },
        };
        resolve(reply);
      };
      res.on("data", (chunk) => {
        size += chunk.length;
        if (size > maxBytes) {
          reject(new Error(`response over ${maxBytes} bytes`));
          req.destroy();
          return;
        }
        chunks.push(chunk);
      });
      res.on("end", finish);
      res.on("error", reject);
    });
    const timer = setTimeout(() => {
      req.destroy(new Error(`request timed out after ${timeout}ms: ${method} ${path}`));
    }, timeout);
    timer.unref?.();
    req.on("error", (error) => {
      // A server may reject a body at its size limit before the client finishes
      // writing. Node reports that write-only EPIPE after the response arrived;
      // read the actual answer rather than failing the assertion on this race.
      if (replyStarted && error.code === "EPIPE") return;
      reject(error);
    });
    if (payload !== null) req.write(payload);
    req.end();
  }).then((res) => {
    if (raw) return res;
    const encoding = String(res.headers["content-encoding"] ?? "").toLowerCase();
    if (!encoding || encoding === "identity") return res;
    try {
      const decoded = encoding === "br" ? brotliDecompressSync(res.bytes) : encoding === "gzip" ? gunzipSync(res.bytes) : encoding === "deflate" ? inflateSync(res.bytes) : res.bytes;
      return { ...res, bytes: decoded, text: decoded.toString("utf8") };
    } catch {
      return res;
    }
  });
}

/** Read an SSE stream until `onEvent` says stop or the timeout fires. Frames are parsed per the SSE wire format. */
export function stream(baseUrl, path, options = {}) {
  const { headers = {}, timeout = 30_000, maxEvents = 20, onEvent, maxBytes = 4 * 1024 * 1024 } = options;
  const url = urlOf(baseUrl, path);
  return new Promise((resolve, reject) => {
    const req = http.request({ hostname: url.hostname, port: Number(url.port) || 80, path: `${url.pathname}${url.search}`, method: "GET", headers }, (res) => {
      const events = [];
      let data = "";
      let event = "";
      let id = "";
      let size = 0;
      let done = false;
      const complete = (error) => {
        if (done) return;
        done = true;
        clearTimeout(timer);
        req.destroy();
        if (error) reject(error);
        else resolve({ status: res.statusCode ?? 0, headers: res.headers, events });
      };
      const frame = () => {
        if (!event && !data) return;
        const item = { event: event || "message", data, id };
        events.push(item);
        data = "";
        event = "";
        if (onEvent?.(item) === "stop" || events.length >= maxEvents) complete();
      };
      const decoder = new StringDecoder("utf8");
      let pending = "";
      res.on("data", (chunk) => {
        size += chunk.length;
        if (size > maxBytes) return complete(new Error(`SSE over ${maxBytes} bytes`));
        pending += decoder.write(chunk);
        const lines = pending.split("\n");
        pending = lines.pop() ?? "";
        for (const line of lines) {
          const fieldLine = line.endsWith("\r") ? line.slice(0, -1) : line;
          if (fieldLine === "") { frame(); continue; }
          if (fieldLine.startsWith(":")) continue;
          const colon = fieldLine.indexOf(":");
          const field = colon < 0 ? fieldLine : fieldLine.slice(0, colon);
          const value = colon < 0 ? "" : fieldLine.slice(colon + 1).replace(/^ /, "");
          if (field === "event") event = value;
          else if (field === "data") data += `${data ? "\n" : ""}${value}`;
          else if (field === "id") id = value;
        }
      });
      res.on("end", () => complete());
      res.on("error", complete);
      if (res.statusCode !== 200) complete(new Error(`SSE status ${res.statusCode}`));
    });
    const timer = setTimeout(() => complete(new Error("SSE timeout")), timeout);
    timer.unref?.();
    req.on("error", reject);
    req.end();
  });
}

/** One browser's cookies. `Cookie` is ours to set; `Set-Cookie` from any answer updates the jar. */
export class CookieJar {
  constructor() {
    this.cookies = new Map();
  }

  apply(res) {
    for (const line of res.headers["set-cookie"] ?? []) {
      const [pair = "", ...attrs] = line.split(";");
      const eq = pair.indexOf("=");
      if (eq < 0) continue;
      const name = pair.slice(0, eq).trim();
      const value = pair.slice(eq + 1).trim();
      const expired = attrs.some((a) => /^\s*Max-Age\s*=\s*0(?:\s|$)/i.test(a));
      if (expired || value === "") this.cookies.delete(name);
      else this.cookies.set(name, value);
    }
    return this;
  }

  header() {
    return [...this.cookies].map(([name, value]) => `${name}=${value}`).join("; ");
  }
}

/** A client bound to one base URL and one browser's cookies. */
export function client(baseUrl, jar = new CookieJar()) {
  return {
    jar,
    async request(path, options = {}) {
      const headers = { ...options.headers };
      const cookie = jar.header();
      if (cookie && headers.Cookie === undefined && headers.cookie === undefined) headers.Cookie = cookie;
      const res = await send(baseUrl, path, { ...options, headers });
      jar.apply(res);
      return res;
    },
    get(path, options) { return this.request(path, { ...options, method: "GET" }); },
    post(path, body, options) { return this.request(path, { ...options, method: "POST", body }); },
    put(path, body, options) { return this.request(path, { ...options, method: "PUT", body }); },
    patch(path, body, options) { return this.request(path, { ...options, method: "PATCH", body }); },
    delete(path, options) { return this.request(path, { ...options, method: "DELETE" }); },
  };
}
