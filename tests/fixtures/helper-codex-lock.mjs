#!/usr/bin/env node
// The fake codex's writer-lock arm, matching 0.177's real lock (rollout/src/writer_lock.rs):
// an exclusive advisory flock held on `<home>/thread-writer-locks/<thread>.lock` for as long
// as the holder lives. The lock primitive is util-linux `flock` — the same whole-file advisory
// lock std's `File::try_lock` takes on Linux — so holder semantics match without this helper
// carrying any lock code of its own.
//   hold <path>    take an exclusive flock and keep it until the spawner dies or this process
//                  is signalled; the holder's stdin pipe is the life signal, so a SIGKILL of
//                  either process releases the lock without a lingering `sleep`
//   held <path>    exit 0 when the lock is taken (a probe would block), exit 1 when free
import { spawn, spawnSync } from "node:child_process";

const [command, lockPath] = process.argv.slice(2);
if (!command || !lockPath) process.exit(2);
if (command === "hold") {
  // `read` blocks until the pipe closes. The pipe is this process's stdin to the flock child,
  // so the lock is held continuously (no gaps between one-second slices) and released as
  // soon as this helper exits, including when the fake codex is killed.
  const holder = spawn("flock", ["-x", lockPath, "sh", "-c", "read line"], { stdio: ["pipe", "ignore", "ignore"] });
  const stop = () => {
    try { holder.kill("SIGTERM"); } catch {}
    process.exit(0);
  };
  process.on("SIGTERM", stop);
  process.on("SIGINT", stop);
  holder.on("exit", () => process.exit(0));
  // A holder whose spawner died must not keep pinning the lock.
  const watch = setInterval(() => { if (process.ppid === 1) stop(); }, 250);
  watch.unref();
  await new Promise(() => {});
}
if (command === "held") process.exit(spawnSync("flock", ["-n", "-x", lockPath, "true"]).status === 1 ? 0 : 1);
process.exit(2);
