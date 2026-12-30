// Puts one Zig package into Zig's own cache before the terminal engine (libghostty-vt) is built.
//
// Ghostty offers `aro` from its own server, but translate_c asks for the same package from Codeberg's git server, and
// Zig 0.17.1 follows that one. When Codeberg does not answer, Zig drops the error and crashes ("General protection
// exception" in createDependenciesSource) instead of naming it. A file already in the cache is used without the
// network, and Zig still checks it against the hash in its name. Never fails a build: without it Zig fetches as before.
// Drop this once Zig reports the failure or libghostty-vt's packages stop needing Codeberg.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, renameSync, writeFileSync } from "node:fs";
import path from "node:path";

// From ghostty's build.zig.zon at the commit libghostty-rs pins; both change together with that pin.
const url = "https://deps.files.ghostty.org/aro-d0c8c4d9c55daa7ef6e40cf0f630a5b5e900989b.tar.gz";
const hash = "aro-0.0.0-JSD1QtuBNwCASyBtNF3pqTl_W3oAJQGEVyFAtrBSE_Pa";

try {
  const env = execFileSync(process.env.ZIG || "zig", ["env"], { encoding: "utf8" });
  const cache = JSON.parse(/\.global_cache_dir = ("(?:[^"\\]|\\.)*")/.exec(env)[1]);
  const file = path.join(cache, "p", `${hash}.tar.gz`);
  if (!existsSync(file)) {
    const answer = await fetch(url, { signal: AbortSignal.timeout(60_000) });
    if (!answer.ok) throw new Error(`${url} answered ${answer.status}`);
    mkdirSync(path.dirname(file), { recursive: true });
    const partial = `${file}.${process.pid}`;
    writeFileSync(partial, Buffer.from(await answer.arrayBuffer()));
    renameSync(partial, file);
  }
  console.log(`zig package ready: ${file}`);
} catch (error) {
  console.warn(`could not fetch a Zig package ahead of the build (${error.message}); Zig will try itself`);
}
