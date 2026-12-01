// Run under Bun by tests/unit/terminal-backend.test.ts: the compiled app's Bun.Terminal branch of spawnPty, probed
// the way the node-pty branch is. Prints the probe's JSON report on one line.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnPty } from "../../src/server/terminal-backend.ts";
import { readProbe, runPtyProbe } from "./pty-probe.mjs";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "awui-pty-probe-"));
try {
  const { pid, out } = await runPtyProbe(spawnPty, dir);
  console.log(JSON.stringify({ pid, ...readProbe(out), out }));
  process.exit(0);
} catch (e) {
  console.error(String(e));
  process.exit(1);
} finally {
  fs.rmSync(dir, { recursive: true, force: true });
}
