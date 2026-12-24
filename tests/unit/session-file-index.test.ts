// Pi and omp find one session's file through a per-directory id→path index, not by
// folding every session file: a new file or a changed directory is found at once.
import { mkdirSync, statSync, utimesSync, writeFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { PiAdapter } from "../../src/server/harness/pi.js";
import { OmpAdapter } from "../../src/server/harness/omp.js";
import { tempDir } from "../helpers/app.js";

const lines = (id: string, cwd: string, text: string) => [
  { type: "session", version: 3, id, timestamp: "2026-01-01T00:00:00.000Z", cwd },
  { type: "message", id: "u1", parentId: null, timestamp: "2026-01-01T00:00:01.000Z", message: { role: "user", content: text } },
  { type: "message", id: "a1", parentId: "u1", timestamp: "2026-01-01T00:00:02.000Z", message: { role: "assistant", content: [{ type: "text", text: `re: ${text}` }], usage: { input: 1, output: 2, cacheRead: 0, cacheWrite: 0, cost: { total: 0 } } } },
].map((line) => JSON.stringify(line)).join("\n") + "\n";

describe("the id→path session index", () => {
  it("finds a Pi session, then a new file written into the same folder, without scanning the others", async () => {
    const home = tempDir("awui-pi-index-");
    const cwd = path.join(home, "proj");
    mkdirSync(cwd, { recursive: true });
    const adapter = new PiAdapter({ command: "pi", env: { ...process.env, PI_CODING_AGENT_DIR: path.join(home, "agent") } });
    const dir = await adapter.resolveSessionDir(cwd);
    mkdirSync(dir, { recursive: true });
    writeFileSync(path.join(dir, "2026-01-01T00-00-00-000Z_first.jsonl"), lines("first", cwd, "one"));
    const first = await adapter.readTranscript({ cwd, nativeId: "first" });
    expect(first?.items.some((item) => item.kind === "user" && item.text === "one")).toBe(true);
    // A new session file in the same directory changes the directory's mtime: it is found at once.
    writeFileSync(path.join(dir, "2026-01-02T00-00-00-000Z_second.jsonl"), lines("second", cwd, "two"));
    const second = await adapter.readTranscript({ cwd, nativeId: "second" });
    expect(second?.items.some((item) => item.kind === "user" && item.text === "two")).toBe(true);
    // A rewritten file is read fresh, and a missing id is null.
    writeFileSync(path.join(dir, "2026-01-01T00-00-00-000Z_first.jsonl"), lines("first", cwd, "changed"));
    const changed = await adapter.readTranscript({ cwd, nativeId: "first" });
    expect(changed?.items.some((item) => item.kind === "user" && item.text === "changed")).toBe(true);
    expect(await adapter.readTranscript({ cwd, nativeId: "missing" })).toBeNull();
    // A header id the file name does not carry is still found, as the session list shows it.
    writeFileSync(path.join(dir, "renamed.jsonl"), lines("inside", cwd, "three"));
    expect(await adapter.readTranscript({ cwd, nativeId: "inside" })).not.toBeNull();
  });

  it("finds an omp session across buckets, including a bucket and file added after the first lookup", async () => {
    const home = tempDir("awui-omp-index-");
    const cwd = path.join(home, "proj");
    mkdirSync(cwd, { recursive: true });
    const root = path.join(home, "sessions");
    const bucket = path.join(root, "-proj");
    mkdirSync(bucket, { recursive: true });
    const adapter = new OmpAdapter({ command: "omp", agentDir: null, sessionDir: root, home });
    writeFileSync(path.join(bucket, "2026-01-01T00-00-00-000Z_first.jsonl"), lines("first", cwd, "one"));
    const first = await adapter.readTranscript({ cwd, nativeId: "first" });
    expect(first?.items.some((item) => item.kind === "user" && item.text === "one")).toBe(true);
    // A second bucket added after the first lookup.
    const other = path.join(root, "-other");
    mkdirSync(other, { recursive: true });
    writeFileSync(path.join(other, "2026-01-02T00-00-00-000Z_second.jsonl"), lines("second", cwd, "two"));
    const second = await adapter.readTranscript({ cwd, nativeId: "second" });
    expect(second?.items.some((item) => item.kind === "user" && item.text === "two")).toBe(true);
    // A new file in the existing bucket (same directory, changed mtime).
    writeFileSync(path.join(bucket, "2026-01-03T00-00-00-000Z_third.jsonl"), lines("third", cwd, "three"));
    const third = await adapter.readTranscript({ cwd, nativeId: "third" });
    expect(third?.items.some((item) => item.kind === "user" && item.text === "three")).toBe(true);
    // A file written in the clock tick the folder was indexed in: the folder's mtime does not move.
    const before = statSync(bucket);
    writeFileSync(path.join(bucket, "2026-01-04T00-00-00-000Z_fourth.jsonl"), lines("fourth", cwd, "four"));
    utimesSync(bucket, before.atime, before.mtime);
    expect(await adapter.readTranscript({ cwd, nativeId: "third" })).not.toBeNull();
    expect(await adapter.readTranscript({ cwd, nativeId: "fourth" })).not.toBeNull();
    expect(await adapter.readTranscript({ cwd, nativeId: "missing" })).toBeNull();
    await adapter.shutdown();
  });
});
