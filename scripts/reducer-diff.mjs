// A differential probe for the chat reducer: the same scripted prompts are sent to
// two servers, and the items each one ends up with are compared field by field.
//
// The reference is the TypeScript server; the Rust port must fold the same
// HarnessEvents into the same ChatItems. Item ids and timestamps are generated per
// run, so they are replaced by their ordinal before the diff: what is compared is
// the shape and the words, which is what a client draws.
//
// Usage: node scripts/reducer-diff.mjs [--keep]
//   AWUI_RUST_BIN   the awui-serve binary (default target/debug/awui-serve)
//   --keep          keep both captures next to the report
import { execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const rustBin = process.env.AWUI_RUST_BIN ?? path.join(root, "target/debug/awui-serve");
// The scripts both fake adapters can play: the reference's vocabulary is wider, so a
// script that only one side knows would compare two different conversations.
const SCRIPTS = ["hello", "tool", "big", "fail", "silent"];

const base = {
  AWUI_HARNESSES: "fake",
  AWUI_HERDR: "0",
  AWUI_FAKE_DELAY_MS: "0",
  SHELL: "/bin/sh",
  AWUI_HEARTBEAT_MS: "150",
};

async function freePort() {
  const net = await import("node:net");
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

async function launch(target) {
  const tmp = mkdtempSync(path.join(tmpdir(), `awui-reducer-diff-${target}-`));
  const port = await freePort();
  const env = {
    ...process.env,
    ...base,
    PORT: String(port),
    HOST: "127.0.0.1",
    XDG_STATE_HOME: path.join(tmp, "state"),
    XDG_CONFIG_HOME: path.join(tmp, "config"),
    WORKSPACE_ROOTS: tmp,
  };
  mkdirSync(path.join(tmp, "state", "awui"), { recursive: true, mode: 0o700 });
  mkdirSync(path.join(tmp, "config", "awui"), { recursive: true, mode: 0o700 });
  writeFileSync(path.join(tmp, "config", "awui", "config.yml"), "");
  const command = target === "ts"
    ? [process.execPath, [path.join(root, "dist/server/server/index.js")]]
    : [rustBin, []];
  const child = (await import("node:child_process")).spawn(command[0], command[1], {
    cwd: root, env, detached: true, stdio: ["ignore", "pipe", "pipe"],
  });
  const log = [];
  child.stdout.on("data", (chunk) => log.push(String(chunk)));
  child.stderr.on("data", (chunk) => log.push(String(chunk)));
  const baseUrl = `http://127.0.0.1:${port}`;
  const deadline = Date.now() + 20_000;
  for (;;) {
    try {
      const res = await fetch(`${baseUrl}/api/health`);
      if (res.ok) break;
    } catch { /* not up yet */ }
    if (Date.now() > deadline) throw new Error(`${target} did not answer: ${log.join("")}`);
    await new Promise((r) => setTimeout(r, 100));
  }
  return { baseUrl, tmp, stop: () => { try { process.kill(-child.pid, "SIGTERM"); } catch { /* gone */ } } };
}

async function call(baseUrl, method, url, body) {
  const res = await fetch(`${baseUrl}${url}`, {
    method,
    headers: body === undefined ? {} : { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  let json;
  try { json = JSON.parse(text); } catch { json = text; }
  if (!res.ok) throw new Error(`${method} ${url} -> ${res.status}: ${text.slice(0, 300)}`);
  return json;
}

/** Ids and clocks are per run, so each one is replaced by the ordinal it first appeared at. */
function normalize(value) {
  const seen = new Map();
  const walk = (node) => {
    if (Array.isArray(node)) return node.map(walk);
    if (node && typeof node === "object") {
      const out = {};
      for (const key of Object.keys(node).sort()) {
        const field = node[key];
        if (/^(id|.*[iI]d|.*[aA]t|at|createdAt|updatedAt|startedAt|endedAt)$/.test(key) && typeof field === "string") {
          if (!seen.has(field)) seen.set(field, `id#${seen.size + 1}`);
          out[key] = seen.get(field);
        } else if (/^(at|.*[aA]t)$/.test(key) && typeof field === "number") {
          out[key] = "t";
        } else {
          out[key] = walk(field);
        }
      }
      return out;
    }
    return node;
  };
  return walk(value);
}

async function capture(server) {
  const workspace = await call(server.baseUrl, "POST", "/api/workspaces/open", { path: server.tmp });
  const out = {};
  for (const script of SCRIPTS) {
    const chat = await call(server.baseUrl, "POST", "/api/chats", { harnessId: "fake", workspaceId: workspace.id });
    await call(server.baseUrl, "POST", `/api/chats/${chat.chatId}/messages`, { text: script });
    const deadline = Date.now() + 10_000;
    for (;;) {
      const snap = await call(server.baseUrl, "GET", `/api/chats/${chat.chatId}`);
      const settled = snap.status === "idle" || snap.status === "error";
      if (settled && Array.isArray(snap.items) && snap.items.length > 0) { out[script] = normalize(snap.items); break; }
      if (Date.now() > deadline) { out[script] = { error: "never settled", snapshot: normalize(snap) }; break; }
      await new Promise((r) => setTimeout(r, 50));
    }
    await call(server.baseUrl, "POST", `/api/chats/${chat.chatId}/dispose`, {}).catch(() => undefined);
  }
  return out;
}

function diff(a, b, at = "") {
  const out = [];
  if (Array.isArray(a) && Array.isArray(b)) {
    if (a.length !== b.length) out.push(`${at}: length ${a.length} vs ${b.length}`);
    for (let i = 0; i < Math.max(a.length, b.length); i++) out.push(...diff(a[i], b[i], `${at}[${i}]`));
    return out;
  }
  if (a && b && typeof a === "object" && typeof b === "object") {
    const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
    for (const key of keys) out.push(...diff(a[key], b[key], `${at}.${key}`));
    return out;
  }
  if (JSON.stringify(a) !== JSON.stringify(b)) out.push(`${at}: ${JSON.stringify(a)} vs ${JSON.stringify(b)}`);
  return out;
}

const ts = await launch("ts");
const rust = await launch("rust");
let tsItems, rustItems;
try {
  tsItems = await capture(ts);
  rustItems = await capture(rust);
} finally {
  ts.stop();
  rust.stop();
}
const report = [];
for (const script of SCRIPTS) {
  const differences = diff(tsItems[script], rustItems[script], script);
  report.push({ script, differences });
}
for (const { script, differences } of report) {
  console.log(`\n=== ${script}: ${differences.length} difference${differences.length === 1 ? "" : "s"}`);
  for (const line of differences.slice(0, 25)) console.log("   " + line);
  if (differences.length > 25) console.log(`   … ${differences.length - 25} more`);
}
const total = report.reduce((n, r) => n + r.differences.length, 0);
writeFileSync(path.join(tmpdir(), "awui-reducer-diff.json"), JSON.stringify({ tsItems, rustItems, report }, null, 2));
console.log(`\ntotal differences: ${total}`);
console.log(`captures: ${path.join(tmpdir(), "awui-reducer-diff.json")}`);
process.exitCode = total === 0 ? 0 : 1;
