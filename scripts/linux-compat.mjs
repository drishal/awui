// What a Linux binary needs from the computer it runs on, and how to build one that needs little.
//
// A program built on NixOS names its loader and libraries by /nix/store paths, so it does not start on any other
// system ("No such file or directory", about a file that is plainly there). One built on a recent distribution asks
// for that distribution's glibc, so it does not start on an older one. Neither shows on the computer that built it,
// so package-serve.mjs reads both facts from the finished binary and names, labels or refuses the package by them.
//
// The portable build is cargo-zigbuild: Zig links against the glibc version it is told to, whatever this computer has.
import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";

/** The oldest glibc a release runs on: Debian 10, Ubuntu 20.04, RHEL 8 (2018). Rust itself asks for 2.17, the client's terminal engine for more. */
export const GLIBC_FLOOR = "2.28";

/** Compare two dotted versions as numbers, so 2.4 comes before 2.28. */
export function compareVersions(a, b) {
  const [left, right] = [a, b].map((version) => version.split(".").map(Number));
  for (let at = 0; at < Math.max(left.length, right.length); at++) {
    const difference = (left[at] ?? 0) - (right[at] ?? 0);
    if (difference !== 0) return Math.sign(difference);
  }
  return 0;
}

/**
 * The facts in `readelf -W -l -d -V`'s output: the loader the binary names, its own library path, and the newest
 * glibc it asks for (null for one that names none, a static binary).
 */
export function parseReadelf(text) {
  const interpreter = text.match(/Requesting program interpreter: ([^\]]+)\]/)?.[1] ?? null;
  const runpath = text.match(/\((?:RUNPATH|RPATH)\)[^[]*\[([^\]]*)\]/)?.[1] ?? null;
  const versions = [...text.matchAll(/\bGLIBC_(\d+(?:\.\d+)+)\b/g)].map((match) => match[1]);
  const glibc = versions.sort(compareVersions).at(-1) ?? null;
  return { interpreter, runpath, glibc, nixOnly: [interpreter, runpath].some((value) => value?.includes("/nix/store/")) };
}

/** Read one binary, or null when this computer has no readelf (binutils). */
export function inspectBinary(file) {
  try {
    return parseReadelf(execFileSync("readelf", ["-W", "-l", "-d", "-V", file], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024, stdio: ["ignore", "pipe", "ignore"] }));
  } catch {
    return null;
  }
}

/** Why a binary may not be released as portable, or null when it may. */
export function portableProblem(facts) {
  if (!facts) return "readelf (binutils) is missing, so the build cannot be checked";
  if (facts.nixOnly) return `it only starts on a computer with this /nix/store (${facts.interpreter})`;
  if (facts.glibc && compareVersions(facts.glibc, GLIBC_FLOOR) > 0) return `it needs glibc ${facts.glibc}, newer than ${GLIBC_FLOOR}`;
  return null;
}

/**
 * The environment a portable cargo-zigbuild runs in. The three changes matter inside this repo's devenv and are
 * harmless elsewhere:
 *   - devenv names its own linker for the target, which cargo-zigbuild respects over Zig, so it is taken out;
 *   - NIX_LD_USE_RESPONSE_FILE=0: rust-overlay's ld.lld wrapper fails when it tries to write a response file;
 *   - ZIG names a small wrapper that gives `zig build` the same target. The terminal engine's build script passes
 *     none when it builds for this computer's own triple, and would then use functions only a newer glibc has.
 */
export function portableEnv(targetDir, triple, env = process.env) {
  const arch = triple.split("-")[0];
  const wrapper = path.join(targetDir, "portable", "zig");
  mkdirSync(path.dirname(wrapper), { recursive: true });
  const zig = env.ZIG ?? "zig";
  writeFileSync(wrapper, `#!/bin/sh\n# Written by scripts/linux-compat.mjs.\nif [ "$1" = build ]; then exec '${zig}' "$@" -Dtarget=${arch}-linux-gnu.${GLIBC_FLOOR}; fi\nexec '${zig}' "$@"\n`);
  chmodSync(wrapper, 0o755);
  const out = { ...env, NIX_LD_USE_RESPONSE_FILE: "0", ZIG: wrapper };
  delete out[`CARGO_TARGET_${triple.toUpperCase().replaceAll("-", "_")}_LINKER`];
  return out;
}
