// Package the desktop client (awui-rune) as the file `awui install desktop` downloads: the portable binary alone,
// packed with zstd, and its SHA-256 beside it. It is a release asset of its own, never part of the server's package:
// it is several times that size, and a computer that only serves awui does not need it.
//
// Usage: node scripts/package-rune.mjs [--out <dir>]     (`npm run build:release:desktop`)
//   AWUI_RUNE_BIN  a portable client that is already built, packaged as it is.
//
// Linux only, and always the portable build (scripts/linux-compat.mjs): `awui install desktop` offers no other.
// Upload both files to the release tagged `v<version>`, the address the installer makes from its own version.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { constants, zstdCompressSync } from "node:zlib";
import { GLIBC_FLOOR, inspectBinary, portableEnv, portableProblem } from "./linux-compat.mjs";

if (process.platform !== "linux") {
  console.error("the desktop client is packaged on Linux only");
  process.exit(1);
}
const root = path.resolve(import.meta.dirname, "..");
const crate = path.join(root, "crates", "awui-rune");
const at = process.argv.indexOf("--out");
const outDir = path.resolve(at >= 0 && process.argv[at + 1] ? process.argv[at + 1] : path.join(root, "dist", "packages"));
const version = String(JSON.parse(readFileSync(path.join(root, "package.json"), "utf8")).version);
const triple = `${{ x64: "x86_64", arm64: "aarch64" }[process.arch] ?? process.arch}-unknown-linux-gnu`;
const targetDir = path.resolve(process.env.CARGO_TARGET_DIR ?? path.join(crate, "target"));

let binary = process.env.AWUI_RUNE_BIN;
if (!binary) {
  // AWUI_RUNE_PORTABLE: the client's build.rs records this computer's library folders in it unless told not to.
  const env = { ...portableEnv(targetDir, triple), CARGO_TARGET_DIR: targetDir, AWUI_RUNE_PORTABLE: "1" };
  execFileSync(process.execPath, [path.join(import.meta.dirname, "zig-packages.mjs")], { stdio: "inherit" });
  // ALSA is the one library it links that Zig does not bring, so the build reads this computer's copy, which may itself
  // want a newer glibc. That is its own matter: the client meets the ALSA of the computer it runs on.
  execFileSync("cargo-zigbuild", ["rustc", "--release", "--locked", "--target", `${triple}.${GLIBC_FLOOR}`, "--", "-C", "link-arg=-Wl,--allow-shlib-undefined"], { cwd: crate, stdio: "inherit", env });
  binary = path.join(targetDir, triple, "release", "awui-rune");
}

const problem = portableProblem(inspectBinary(binary));
if (problem) throw new Error(`not a portable build: ${problem}`);

const client = readFileSync(binary);
const packed = zstdCompressSync(client, { params: { [constants.ZSTD_c_compressionLevel]: 19 } });
const name = `awui-rune-${version}-${triple}.zst`;
const file = path.join(outDir, name);
const digest = createHash("sha256").update(packed).digest("hex");
mkdirSync(outDir, { recursive: true });
writeFileSync(file, packed);
writeFileSync(`${file}.sha256`, `${digest}  ${name}\n`);
const mebibytes = (bytes) => (bytes / (1024 * 1024)).toFixed(1);
console.log(`wrote ${file} (${mebibytes(packed.length)} MiB, ${mebibytes(client.length)} MiB installed)\n  sha256   ${digest}\n  Upload it and its .sha256 to the release tagged v${version}.`);
