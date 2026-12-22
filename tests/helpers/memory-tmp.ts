// The unit suite's temporary folder, in memory where the machine has one. The room store syncs every record to disk on
// purpose, and with every worker syncing at once on a busy disk a two-bot turn took longer than a test's 20 s: the
// tests that failed were the ones that wrote most. In memory a sync costs nothing, and the whole suite is far quicker.
// A TMPDIR someone set themselves outside the system's own is kept.
import { mkdtempSync, rmSync, statfsSync } from "node:fs";

const MEMORY = "/dev/shm";
const ROOM = 1024 ** 3;

export default function setup(): (() => void) | undefined {
  const set = process.env.TMPDIR;
  if (process.platform !== "linux" || (set && set !== "/tmp" && !set.startsWith("/tmp/"))) return undefined;
  let dir: string;
  try {
    const fs = statfsSync(MEMORY);
    if (fs.bavail * fs.bsize < ROOM) return undefined;
    dir = mkdtempSync(`${MEMORY}/awui-unit-`);
  } catch {
    return undefined;
  }
  process.env.TMPDIR = dir;
  return () => {
    if (set === undefined) delete process.env.TMPDIR;
    else process.env.TMPDIR = set;
    rmSync(dir, { recursive: true, force: true });
  };
}
