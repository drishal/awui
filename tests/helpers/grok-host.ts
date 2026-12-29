// Grok 2's session store as a test home: `fixtures/grok-host/sessions.json` holds real sessions Grok 2.0.31 wrote
// (cut to the parts awui reads, paths replaced), and this puts them back into the files and SQLite rows they came from.
// Rust's twin is grok_host.rs's tests; both must read `expected.json` out of them.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";

export const GROK_HOST_FIXTURES = path.join(import.meta.dirname, "..", "fixtures", "grok-host");

interface StoredSession {
  meta: Record<string, unknown>;
  usage?: unknown;
  child?: boolean;
  blobs: Record<string, { b64?: string; text?: string }>;
}

export function plantGrokHost(grokHome: string, project: string, change: (id: string, session: StoredSession) => void = () => undefined): void {
  const { sessions } = JSON.parse(readFileSync(path.join(GROK_HOST_FIXTURES, "sessions.json"), "utf8")) as { sessions: Record<string, StoredSession> };
  const host = path.join(grokHome, "agent-host");
  mkdirSync(path.join(host, "grok-task-depths"), { recursive: true });
  for (const [id, session] of Object.entries(sessions)) {
    session.meta.workspacePaths = [project];
    change(id, session);
    const dir = path.join(host, "sessions", id);
    mkdirSync(dir, { recursive: true });
    writeFileSync(path.join(dir, "meta.json"), JSON.stringify(session.meta));
    if (session.usage) writeFileSync(path.join(dir, "usage.json"), JSON.stringify(session.usage));
    if (session.child) writeFileSync(path.join(host, "grok-task-depths", id), "1");
    const db = new DatabaseSync(path.join(dir, "session.sqlite"));
    db.exec("CREATE TABLE ItemTable (key TEXT PRIMARY KEY, value BLOB); CREATE TABLE cursorDiskKV (key TEXT PRIMARY KEY, value BLOB)");
    db.prepare("INSERT INTO ItemTable VALUES ('agentHost:sessionManifest', ?)").run(JSON.stringify({ latestRootBlobIdHex: session.meta.latestRootBlobIdHex }));
    const put = db.prepare("INSERT INTO cursorDiskKV VALUES (?, ?)");
    for (const [hash, blob] of Object.entries(session.blobs)) put.run(`agentKv:blob:${hash}`, blob.text ?? Buffer.from(blob.b64 ?? "", "base64"));
    db.close();
  }
}
