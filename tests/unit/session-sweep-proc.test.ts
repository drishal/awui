// A /proc listing that fails must not crash anything: a session listing is then empty, and the delayed SIGKILL of a closed
// terminal (a timer, so an exception in it would be uncaught) does nothing. Linux only: elsewhere there is no /proc to fail.
import { spawn, type ChildProcess } from "node:child_process";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ProjectPty } from "../../src/server/terminal-backend.js";
import { sessionGroups, startTicksOf } from "../../src/server/session-sweep.js";
import { TerminalManager } from "../../src/server/terminal.js";

const children: ChildProcess[] = [];
afterEach(() => {
  for (const child of children.splice(0)) {
    try { if (child.pid) process.kill(-child.pid, "SIGKILL"); } catch { /* gone */ }
  }
  vi.restoreAllMocks();
});

const failListing = () => { throw Object.assign(new Error("EACCES"), { code: "EACCES" }); };

describe.skipIf(process.platform !== "linux")("a /proc listing that fails", () => {
  it("makes sessionGroups return an empty list", async () => {
    const child = spawn("sleep", ["30"], { detached: true, stdio: "ignore" });
    children.push(child);
    const pid = child.pid as number;
    await vi.waitFor(() => expect(sessionGroups(pid)).toEqual([pid]));
    expect(sessionGroups(pid, { processes: failListing })).toEqual([]);
  });

  it("leaves the SIGKILL timer quiet, and kills nothing", async () => {
    const child = spawn("sleep", ["30"], { detached: true, stdio: "ignore" });
    children.push(child);
    const pid = child.pid as number;
    await vi.waitFor(() => expect(sessionGroups(pid)).toEqual([pid]));
    const fake: ProjectPty = { pid, onData: () => ({ dispose: () => undefined }), onExit: () => ({ dispose: () => undefined }), write: () => undefined, resize: () => undefined, kill: () => undefined };
    const manager = new TerminalManager({ spawn: () => fake, killGraceMs: 50 });
    const ws = { id: "w-proc", name: "proc", path: process.cwd() };
    const { id } = await manager.create(ws, 80, 24);
    expect(startTicksOf(pid)).toBeDefined();
    const kills = vi.spyOn(process, "kill");
    expect(sessionGroups(pid, { processes: failListing })).toEqual([]);
    try {
      manager.close(ws, id);
      await new Promise((r) => setTimeout(r, 300)); // past the grace: an uncaught exception in the timer would fail the run
      expect(kills.mock.calls.filter(([, signal]) => signal === "SIGKILL")).toEqual([]);
    } finally { kills.mockRestore(); }
    expect(child.exitCode).toBeNull();
  });
});
