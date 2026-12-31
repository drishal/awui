// Re-downloads the libghostty-vt WebAssembly build awui vendors (src/web/terminal/ghostty-vt-<version>-small.wasm) and
// checks it against the SHA-256 recorded here. The file is committed, so nothing fetches it at build time; this is how
// a maintainer verifies the committed bytes or bumps the version (change VERSION and SHA256 together, read the release
// notes, and rerun tests/unit/ghostty-vt.test.ts: vt.ts reads every struct layout from the module and fails loudly).
//   node scripts/fetch-ghostty-vt.mjs            download to a temp file, compare with the committed one
//   node scripts/fetch-ghostty-vt.mjs --write    replace the committed file (only if the hash matches)
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";

const VERSION = "1.1.0";
const SHA256 = "88a0576be140e0e2202b8308973f72dc4a218a0802f3223593fadcb816a2101b";
const URL_ = `https://release.files.ghostty.org/libghostty-vt/${VERSION}/ghostty-vt-${VERSION}-small.wasm`;
const target = path.join(import.meta.dirname, "..", "src", "web", "terminal", `ghostty-vt-${VERSION}-small.wasm`);

const sha = (bytes) => createHash("sha256").update(bytes).digest("hex");

const response = await fetch(URL_);
if (!response.ok) throw new Error(`${URL_}: HTTP ${response.status}`);
const bytes = Buffer.from(await response.arrayBuffer());
if (sha(bytes) !== SHA256) {
  console.error(`sha256 mismatch for ${URL_}\n  expected ${SHA256}\n  got      ${sha(bytes)}`);
  process.exit(1);
}
console.log(`downloaded ${bytes.length} bytes, sha256 ${SHA256} ✓`);
if (process.argv.includes("--write")) {
  writeFileSync(target, bytes);
  console.log(`wrote ${target}`);
} else {
  let committed = null;
  try { committed = readFileSync(target); } catch { /* not vendored yet */ }
  if (committed && sha(committed) === SHA256) console.log(`${target} matches`);
  else { console.error(`${target} ${committed ? "differs from the release" : "is missing"}; run with --write`); process.exit(1); }
}
