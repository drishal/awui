import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { StderrTail, stderrReason, terminateChild } from "../../src/server/harness/child-process.js";
import { drainOwnedHarnesses, liveOwnedHarnesses, spawnOwnedHarness } from "../../src/server/platform-win.js";

const alive = (pid: number): boolean => {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === "EPERM";
  }
};
const gone = async (pid: number, ms = 8_000): Promise<boolean> => {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (!alive(pid)) return true;
    await new Promise((r) => setTimeout(r, 25));
  }
  return !alive(pid);
};
const scratch = (source: string): string => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "awui-owned-"));
  const file = path.join(dir, "child.mjs");
  writeFileSync(file, source);
  return file;
};
const ownsProcess = process.platform !== "win32";

describe("what a harness child said before it died", () => {
  it("keeps the last few lines, without a spinner's escapes, bounded", () => {
    expect(stderrReason("one\ntwo\nthree\nfour\n")).toBe("two three four");
    expect(stderrReason("\u001b[2K\u001b[1Grefused: /home/u/.hermes is owned by a running gateway\n")).toBe("refused: /home/u/.hermes is owned by a running gateway");
    expect(stderrReason("   \n\n")).toBeNull();
    expect(stderrReason("x".repeat(500), 3, 100)).toHaveLength(100);
    expect(stderrReason("first\nsecond", 1)).toBe("second");
  });

  it("reads a child's stderr as it arrives", async () => {
    const child = spawn(process.execPath, ["-e", 'process.stderr.write("first\\nsecond\\n"); process.exit(1)'], { stdio: ["pipe", "pipe", "pipe"] });
    const stderr = new StderrTail(child);
    await new Promise((done) => child.once("exit", done));
    // The tail is read when the exit is handled, so a child that prints and dies at once still has a reason.
    expect(stderr.reason()).toBe("first second");
  });

  it("forgets the oldest output once the tail is full", async () => {
    const child = spawn(process.execPath, ["-e", 'process.stderr.write("A".repeat(50) + "\\n" + "REASON\\n"); process.exit(1)'], { stdio: ["pipe", "pipe", "pipe"] });
    const stderr = new StderrTail(child, 20);
    await new Promise((done) => child.once("exit", done));
    const reason = stderr.reason() ?? "";
    expect(reason).toMatch(/^A+ REASON$/);
    // Fifty A's were written; the 20-character tail is all that is kept of them.
    expect(reason.length).toBeLessThan(25);
  });
});

describe.skipIf(!ownsProcess)("owned harness process groups", () => {
  it("wrapper exits first and TERM-ignoring MCP dies", async () => {
    // The leader spawns a grandchild in its group that ignores SIGTERM and holds stdout
    // open, then exits at once. The group must still be terminated and the grandchild die.
    const file = scratch(`
      import { spawn } from "node:child_process";
      const mcp = spawn(process.execPath, ["-e", "process.on('SIGTERM', () => {}); setInterval(() => {}, 100000); process.stdout.write('ready\\\\n');"], { stdio: ["ignore", "pipe", "pipe"] });
      mcp.stdout.once("data", () => process.stdout.write("pid " + mcp.pid + "\\n", () => process.exit(0)));
    `);
    const child = spawnOwnedHarness(process.execPath, [file], { cwd: os.tmpdir(), env: process.env, stdio: ["pipe", "pipe", "pipe"] });
    let output = "";
    const grandchildPid = await new Promise<number>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`no pid: ${output} file=${file}`)), 5_000);
      child.stdout.on("data", (chunk: Buffer) => {
        output += chunk.toString();
        const match = /pid (\d+)/.exec(output);
        if (match) {
          clearTimeout(timer);
          resolve(Number(match[1]));
        }
      });
    });
    await new Promise((done) => child.once("exit", done));
    // The leader is gone; the TERM-ignoring grandchild is still in the group.
    expect(alive(grandchildPid)).toBe(true);
    await terminateChild(child, 150);
    expect(await gone(grandchildPid)).toBe(true);
    expect(liveOwnedHarnesses()).toBe(0);
  });

  it("unexpected exit cleans inherited pipes", async () => {
    const file = scratch(`
      import { spawn } from "node:child_process";
      spawn(process.execPath, ["-e", "process.on('SIGTERM', () => {}); setInterval(() => {}, 100000); process.stdout.write('x');"], { stdio: ["ignore", "inherit", "inherit"] });
      process.stdout.write("leaving\\n");
      process.exit(0);
    `);
    const child = spawnOwnedHarness(process.execPath, [file], { cwd: os.tmpdir(), env: process.env, stdio: ["pipe", "pipe", "pipe"] });
    const closed = new Promise<boolean>((resolve) => {
      const timer = setTimeout(() => resolve(false), 4_000);
      child.once("close", () => {
        clearTimeout(timer);
        resolve(true);
      });
    });
    expect(await closed).toBe(true);
    await drainOwnedHarnesses(200);
    expect(liveOwnedHarnesses()).toBe(0);
  });

  it("sibling group and server survive", async () => {
    const file = scratch('setInterval(() => {}, 100000);');
    const sibling = spawn(process.execPath, [file], { cwd: os.tmpdir(), env: process.env, stdio: ["ignore", "ignore", "ignore"], detached: true });
    const child = spawnOwnedHarness(process.execPath, [file], { cwd: os.tmpdir(), env: process.env, stdio: ["pipe", "pipe", "pipe"] });
    try {
      await terminateChild(child, 150);
      expect(alive(sibling.pid as number)).toBe(true);
      expect(alive(process.pid)).toBe(true);
    } finally {
      try {
        process.kill(-(sibling.pid as number), "SIGKILL");
      } catch {
        sibling.kill("SIGKILL");
      }
    }
  });

  it("double terminate and failed spawn are safe", async () => {
    const file = scratch('setInterval(() => {}, 100000);');
    const child = spawnOwnedHarness(process.execPath, [file], { cwd: os.tmpdir(), env: process.env, stdio: ["pipe", "pipe", "pipe"] });
    const first = terminateChild(child, 150);
    const second = terminateChild(child, 150);
    expect(second).toBe(first);
    await Promise.all([first, second]);
    const missing = spawnOwnedHarness(path.join(os.tmpdir(), "awui-no-such-binary"), [], { cwd: os.tmpdir(), env: process.env, stdio: ["pipe", "pipe", "pipe"] });
    await terminateChild(missing, 100);
    expect(liveOwnedHarnesses()).toBe(0);
  });

  it("SIGINT drains groups", async () => {
    const file = scratch(`
      import { spawn } from "node:child_process";
      const stubborn = spawn(process.execPath, ["-e", "process.on('SIGTERM', () => {}); setInterval(() => {}, 100000); process.stdout.write('ready\\\\n');"], { stdio: ["ignore", "pipe", "pipe"] });
      stubborn.stdout.once("data", () => { process.stdout.write("pid " + stubborn.pid + "\\n"); });
    `);
    const child = spawnOwnedHarness(process.execPath, [file], { cwd: os.tmpdir(), env: process.env, stdio: ["pipe", "pipe", "pipe"] });
    let output = "";
    const grandchildPid = await new Promise<number>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`no pid: ${output}`)), 5_000);
      child.stdout.on("data", (chunk: Buffer) => {
        output += chunk.toString();
        const match = /pid (\d+)/.exec(output);
        if (match) {
          clearTimeout(timer);
          resolve(Number(match[1]));
        }
      });
    });
    // The shutdown path drains owned groups within its budget.
    await drainOwnedHarnesses(200);
    expect(await gone(grandchildPid)).toBe(true);
    expect(await gone(child.pid as number)).toBe(true);
    expect(liveOwnedHarnesses()).toBe(0);
  });
});
