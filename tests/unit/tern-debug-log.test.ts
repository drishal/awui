import { chmodSync, mkdtempSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { DEBUG_LOG_WARNING, openDebugLog } from "../../vendor/tern/src/tern/debug-log.js";

const dir = () => mkdtempSync(path.join(tmpdir(), "awui-tern-log-"));
const modeOf = (file: string) => statSync(file).mode & 0o777;
const linesOf = (file: string) => readFileSync(file, "utf8").split("\n").filter((l) => l.length > 0);

describe("the Tern debug log", () => {
  it("returns null when no file is set", () => {
    expect(openDebugLog(undefined)).toBeNull();
  });

  it("creates the file 0600 with the warning as its first line", () => {
    const file = path.join(dir(), "tern.log");
    const log = openDebugLog(file);
    expect(log).not.toBeNull();
    expect(modeOf(file)).toBe(0o600);
    const lines = linesOf(file);
    expect(lines).toHaveLength(1);
    expect(JSON.parse(lines[0] as string)).toEqual({ warning: DEBUG_LOG_WARNING });
  });

  it("tightens an existing file to 0600 and keeps appending", () => {
    const file = path.join(dir(), "tern.log");
    writeFileSync(file, `${JSON.stringify({ t: 1 })}\n`, { mode: 0o644 });
    const log = openDebugLog(file);
    expect(modeOf(file)).toBe(0o600);
    log?.({ t: 2 });
    // A non-empty file gets no second warning; the line lands after the old ones.
    expect(linesOf(file)).toEqual([JSON.stringify({ t: 1 }), JSON.stringify({ t: 2 })]);
  });

  it("warns once in an empty file, then appends after it", () => {
    const file = path.join(dir(), "tern.log");
    writeFileSync(file, "");
    chmodSync(file, 0o644);
    const log = openDebugLog(file);
    expect(modeOf(file)).toBe(0o600);
    log?.({ t: 7 });
    const lines = linesOf(file);
    expect(lines).toHaveLength(2);
    expect(JSON.parse(lines[0] as string)).toEqual({ warning: DEBUG_LOG_WARNING });
    expect(JSON.parse(lines[1] as string)).toEqual({ t: 7 });
  });
});
