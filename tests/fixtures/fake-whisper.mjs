#!/usr/bin/env node
import { appendFileSync } from "node:fs";
import { createServer } from "node:http";
import { Readable } from "node:stream";
import { setTimeout as delay } from "node:timers/promises";
import { pathToFileURL } from "node:url";

export const FAKE_TRANSCRIPT = "make the header sticky";

export async function startFakeWhisper({ port = 0, log } = {}) {
  const calls = [];
  const server = createServer(async (req, res) => {
    const route = /^\/(?:([^/]+)\/)?v1\/audio\/transcriptions$/.exec(req.url ?? "");
    if (req.method !== "POST" || !route) return res.writeHead(404).end();
    try {
      const form = await new Response(Readable.toWeb(req), { headers: req.headers }).formData();
      const file = form.get("file");
      const model = form.get("model");
      const format = form.get("response_format");
      if (!(file instanceof File) || !file.size || !model || format !== "json") return res.writeHead(400).end();
      const call = {
        bytes: file.size, media: file.type, filename: file.name, model, language: form.get("language"),
        hasAuthorization: Boolean(req.headers.authorization),
      };
      calls.push(call);
      if (log) appendFileSync(log, `${JSON.stringify(call)}\n`);
      if (route[1] === "fail") return res.writeHead(500).end("provider reply contains pretend-voice-key");
      if (route[1] === "delay") await delay(100, undefined, { ref: false });
      const text = route[1] === "empty" ? "" : route[1] === "long" ? "x".repeat(20_100) : `  ${FAKE_TRANSCRIPT}  `;
      res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ text }));
    } catch {
      res.writeHead(400).end();
    }
  });
  await new Promise((resolve, reject) => server.listen(port, "127.0.0.1", resolve).once("error", reject));
  return {
    url: `http://127.0.0.1:${server.address().port}`,
    calls,
    close: () => new Promise((resolve) => { server.close(resolve); server.closeAllConnections(); }),
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const logIndex = process.argv.indexOf("--log");
  const { url } = await startFakeWhisper({
    port: Number(process.argv[2]) || 0,
    log: logIndex < 0 ? undefined : process.argv[logIndex + 1],
  });
  console.log(url);
}
