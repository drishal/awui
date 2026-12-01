// The PTY must be the shell's controlling terminal in both backends. The compiled app's Bun.Terminal branch once
// handed the shell a pty that was not its controlling tty (fish: "No TTY for interactive shell", ^C dead), which
// nothing noticed because the shell still printed and echoed. The probe asks the shell itself.
import { execFile } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { promisify } from "node:util";
import { describe, expect, it } from "vitest";
import { spawnPty } from "../../src/server/terminal-backend.js";
// @ts-expect-error — a plain .mjs fixture shared with the Bun driver
import { readProbe, runPtyProbe } from "../fixtures/pty-probe.mjs";

const run = promisify(execFile);
const hasBun = await run("bun", ["--version"]).then(() => true, () => false);
const posix = process.platform !== "win32";

function expectControllingTty(r: { ctty?: string; term?: string; size?: string; tpgid?: number; status?: string }) {
  expect(r.ctty).toBe("yes"); // /dev/tty opens only for a session's controlling terminal
  if (r.tpgid !== undefined) expect(r.tpgid).toBeGreaterThan(0); // the terminal has a foreground process group (ps may be missing)
  expect(r.term).toBe("xterm-256color");
  expect(r.size).toBe("30 100");
  expect(r.status).toBe("130"); // ^C (0x03) became SIGINT for the foreground `sleep 30`
}

describe.skipIf(!posix)("spawnPty", () => {
  it("node-pty: the pty is the shell's controlling tty and ^C interrupts a foreground job", async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "awui-pty-node-"));
    try {
      const { out } = await runPtyProbe(spawnPty, dir);
      expectControllingTty(readProbe(out));
    } finally { fs.rmSync(dir, { recursive: true, force: true }); }
  });

  it.skipIf(!hasBun)("Bun.Terminal: the pty is the shell's controlling tty and ^C interrupts a foreground job", async () => {
    const { stdout } = await run("bun", [path.resolve("tests/fixtures/pty-probe-bun.mjs")], { timeout: 15_000 });
    const report = JSON.parse(stdout.trim().split("\n").pop() ?? "{}");
    expectControllingTty(report);
    expect(report.pid).toBeGreaterThan(0);
  }, 20_000);
});
