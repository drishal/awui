// A /proc listing that fails must not crash anything: a session listing is then empty, and the delayed SIGKILL of a closed
// terminal (a timer, so an exception in it would be uncaught) does nothing. Linux only: elsewhere there is no /proc to fail.
import { spawn, type ChildProcess } from "node:child_process";
import * as fs from "node:fs";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ProjectPty } from "../../src/server/terminal-backend.js";

vi.mock("node:fs", async (importOriginal) => {
  const actual = await importOriginal<typeof import("node:fs")>();
  return { ...actual, readdirSync: vi.fn(actual.readdirSync) };
});

const { sessionGroups, startTicksOf } = await import("../../src/server/session-sweep.js");
const { TerminalManager } = await import("../../src/server/terminal.js");

const children: ChildProcess[] = [];
afterEach(() => {
  vi.mocked(fs.readdirSync).mockRestore?.();
  for (const child of children.splice(0)) { try { if (child.pid) process.kill(-child.pid, "SIGKILL"); } catch { /* gone */ } }
});

describe.skipIf(process.platform !== "linux")("a /proc listing that fails", () => {
  const failListing = () => vi.mocked(fs.readdirSync).mockImplementation((() => { throw Object.assign(new Error("EACCES"), { code: "EACCES" }); }) as never);

  it("makes sessionGroups return an empty list", async () => {
    const child = spawn("sleep", ["30"], { detached: true, stdio: "ignore" });
    children.push(child);
    const pid = child.pid as number;
    await vi.waitFor(() => expect(sessionGroups(pid)).toEqual([pid]));
    failListing();
    expect(sessionGroups(pid)).toEqual([]);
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
    failListing();
    try {
      manager.close(ws, id);
      await new Promise((r) => setTimeout(r, 300)); // past the grace: an uncaught exception in the timer would fail the run
      expect(kills.mock.calls.filter(([, signal]) => signal === "SIGKILL")).toEqual([]);
    } finally { kills.mockRestore(); }
    expect(child.exitCode).toBeNull();
  });
});
