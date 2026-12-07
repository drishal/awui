// Package `awui-serve` as one tarball: the stripped binary, a short README, and its
// SHA-256. Plan v2 §10.8 asks for AppImage, deb and tarball; the tarball is the one this
// box can build and the one any Linux runs, so it is the one scripted here.
//
// The binary already carries the web bundle (crates/awui-serve/build.rs bakes dist/web
// in at build time), so a packaged binary serves the UI with no folder beside it — that
// is asserted by the verification step below, not assumed.
//
// Usage: node scripts/package-serve.mjs [--target <triple>] [--out <dir>]
//   AWUI_SERVE_BIN  the binary to package (default target/release/awui-serve)
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import net from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const at = args.indexOf(name);
  return at >= 0 && args[at + 1] ? args[at + 1] : fallback;
};
const binary = flag("--binary", process.env.AWUI_SERVE_BIN ?? path.join(root, "target/release/awui-serve"));
const outDir = path.resolve(flag("--out", path.join(root, "dist", "packages")));

if (!existsSync(binary)) {
  console.error(`no binary at ${binary}\nBuild one first: devenv shell -- cargo build --release -p awui-serve`);
  process.exit(1);
}

/** The version the binary reports, so a package name matches what it answers with. */
const version = (() => {
  try {
    const pkg = JSON.parse(readFileSync(path.join(root, "package.json"), "utf8"));
    return String(pkg.version ?? "0.0.0");
  } catch {
    return "0.0.0";
  }
})();

/** The triple this binary was built for, so two packages never share a name. */
const triple = flag("--target", (() => {
  // rustc knows the triple exactly, but it is only on PATH inside the dev shell; a
  // packaging run that only has the binary still names its platform from Node's own.
  try {
    const host = execFileSync("rustc", ["-vV"], { encoding: "utf8" })
      .split("\n")
      .find((line) => line.startsWith("host:"))
      ?.slice("host:".length)
      .trim();
    if (host) return host;
  } catch {
    /* no rustc here: fall through to the platform's own name */
  }
  const arch = { x64: "x86_64", arm64: "aarch64" }[process.arch] ?? process.arch;
  const os = { linux: "unknown-linux-gnu", darwin: "apple-darwin", win32: "pc-windows-msvc" }[process.platform] ?? process.platform;
  return `${arch}-${os}`;
})());

console.log(`packaging ${binary} for ${triple}`);
const staging = path.join(tmpdir(), `awui-serve-package-${process.pid}`);
rmSync(staging, { recursive: true, force: true });
mkdirSync(path.join(staging, "awui-serve"), { recursive: true });
const staged = path.join(staging, "awui-serve", "awui-serve");
copyFileSync(binary, staged);

// Strip before measuring: the size gate is about what a person downloads.
try {
  execFileSync("strip", [staged]);
} catch {
  console.warn("strip is not available; the package carries debug symbols");
}

const bytes = readFileSync(staged).length;
const mebibytes = (bytes / (1024 * 1024)).toFixed(2);

writeFileSync(
  path.join(staging, "awui-serve", "README.md"),
  `# awui-serve ${version}

One binary, one port: the awui server and the web UI it serves.

    ./awui-serve --port 4783

The web bundle is inside the binary; there is no folder to keep beside it. State lives in
\`\$XDG_STATE_HOME/awui\`, settings in \`~/.config/awui/config.yml\`. Run \`awui doctor\` to
check this machine, or open the URL it prints — the first run serves loopback without a
sign-in and refuses remote peers until a password is set.

Built for ${triple}; stripped size ${mebibytes} MiB.
`,
);

mkdirSync(outDir, { recursive: true });
const name = `awui-serve-${version}-${triple}`;
const archive = path.join(outDir, `${name}.tar.gz`);
rmSync(archive, { force: true });
execFileSync("tar", ["-czf", archive, "-C", path.join(staging, "awui-serve"), "."]);
console.log(`  wrote ${archive} (${(readFileSync(archive).length / (1024 * 1024)).toFixed(2)} MiB)`);
console.log("  verifying it runs from an empty folder");

/**
 * Run the packaged binary from an empty folder and check it serves the UI it carries.
 *
 * Done in one shell: a Node server started from here kept this process alive after the
 * check and hung the packaging run twice. A subshell that starts it, reads it with curl
 * and kills it has no event loop to leak.
 */
function verify() {
  const sandbox = path.join(staging, "run");
  for (const dir of ["state/awui", "config/awui", "ws"]) mkdirSync(path.join(sandbox, dir), { recursive: true });
  // The packaged binary, dropped into the empty folder the way a person would unpack it.
  copyFileSync(staged, path.join(sandbox, "awui-serve"));
  writeFileSync(path.join(sandbox, "config", "awui", "config.yml"), "");
  const script = path.join(sandbox, "check.sh");
  writeFileSync(
    script,
    `set -eu
cd "$1"
PORT="$2" AWUI_CONFIG_DIR="" WORKSPACE_ROOTS="$1/ws" XDG_STATE_HOME="$1/state" XDG_CONFIG_HOME="$1/config" AWUI_HERDR=0 ./awui-serve >server.log 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
i=0
until curl -fsS "http://127.0.0.1:$2/api/health" >/dev/null 2>&1; do
  i=$((i+1))
  if [ $i -ge 100 ]; then echo "no health answer"; cat server.log; exit 1; fi
  sleep 0.2
done
root=$(curl -fsS -o page.html -w '%{http_code}' "http://127.0.0.1:$2/")
asset=$(grep -o '/assets/[A-Za-z0-9._-]*\.js' page.html | head -1)
if [ -z "$asset" ]; then echo "no asset in the page"; exit 1; fi
asset_status=$(curl -fsS -o /dev/null -w '%{http_code}' "http://127.0.0.1:$2$asset")
echo "$root $asset $asset_status"
`,
  );
  const port = 4900 + Math.floor(Math.random() * 80);
  const result = execFileSync("bash", [script, sandbox, String(port)], { encoding: "utf8" });
  const [rootStatus, asset, assetStatus] = result.trim().split(" ");
  if (rootStatus !== "200" || assetStatus !== "200") {
    throw new Error(`the packaged binary did not serve its UI: ${result}\n${readFileSync(path.join(sandbox, "server.log"), "utf8")}`);
  }
  const page = readFileSync(path.join(sandbox, "page.html"));
  return { asset, pageBytes: page.length };
}

try {
  const served = verify();
  const digest = execFileSync("sha256sum", [archive], { encoding: "utf8" }).split(" ")[0];
  console.log(`packaged ${archive}`);
  console.log(`  binary   ${mebibytes} MiB stripped (plan v2 §10.9 target: ≤ 25 MiB)`);
  console.log(`  sha256   ${digest}`);
  console.log(`  verified it serves its own UI from an empty folder: a ${served.pageBytes}-byte page and ${served.asset}`);
  writeFileSync(`${archive}.sha256`, `${digest}  ${path.basename(archive)}\n`);
} finally {
  rmSync(staging, { recursive: true, force: true });
}
// Everything this script started is done; leaving is the point of a build step.
process.exit(0);
