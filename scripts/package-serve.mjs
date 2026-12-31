// Package `awui-serve` as one tarball, an AppImage, and a .deb: the stripped
// binary, a short README, and its SHA-256; the AppDir with a .desktop file and
// an icon; the control file with a systemd user unit. Plan v2 §10.8 asks for
// all three; the tarball is the one any Linux runs, the AppImage and deb are
// built by this script when their tools are present (this box needs
// `nix shell nixpkgs#appimagetool nixpkgs#dpkg -c` around it). On Windows the
// package is a .zip with the two .exe files, made with the tar Windows ships.
//
// The binary already carries the web bundle (crates/awui-serve/build.rs bakes
// dist/web in at build time), so a packaged binary serves the UI with no folder
// beside it — that is asserted by the verification step below, not assumed.
//
// Usage: node scripts/package-serve.mjs [--portable] [--target <triple>] [--out <dir>]
//        [--appimage] [--deb] [--skip-verify] [--appimage-extract-and-run]
//   --portable      Linux: build the release that runs on other computers (glibc
//                   2.28 and later) with cargo-zigbuild, and refuse to write one
//                   that would not (scripts/linux-compat.mjs). `npm run
//                   build:release` is this. Without it the package is built with
//                   this computer's own libraries, and says what it needs.
//   AWUI_SERVE_BIN  the binary to package (default target/release/awui-serve)
//   AWUI_TUI_BIN    a prebuilt awui-tui to stage beside it (default: built here
//                   into the same target when cargo is available; a package
//                   without one still runs, the launcher falls back to lookup).
//   Without --appimage/--deb, all three are built when their tools exist.
//
// The compiled one-binary also embeds the client inside itself: rebuilding
// awui-serve with AWUI_TUI_BINARY pointed at the same staged awui-tui bakes the
// bytes in (crates/awui-serve/build.rs), so a bare binary run materializes its
// own client into the state folder on first `awui tui`.
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import net from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { GLIBC_FLOOR, compareVersions, inspectBinary, portableEnv, portableProblem } from "./linux-compat.mjs";

const root = path.resolve(import.meta.dirname, "..");
const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const at = args.indexOf(name);
  return at >= 0 && args[at + 1] ? args[at + 1] : fallback;
};
const has = (name) => args.includes(name);
const windows = process.platform === "win32";
const exe = windows ? ".exe" : "";
const serverName = `awui-serve${exe}`;
const targetDir = path.resolve(root, process.env.CARGO_TARGET_DIR ?? "target");
const portable = has("--portable");
if (portable && process.platform !== "linux") {
  console.error("--portable is for Linux: a macOS or Windows build already runs on other computers");
  process.exit(1);
}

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

// cargo-zigbuild builds for a named target, so its binaries land in that target's own folder.
const binary = flag("--binary", process.env.AWUI_SERVE_BIN ?? path.join(targetDir, ...(portable ? [triple] : []), "release", serverName));
const outDir = path.resolve(flag("--out", path.join(root, "dist", "packages")));
const wantAppImage = has("--appimage");
const wantDeb = has("--deb");
const skipVerify = has("--skip-verify");
const extractAndRun = has("--appimage-extract-and-run");
// The TUI sidecar: an explicit path wins, else the one this script builds into the
// same cargo target (never a second CARGO_TARGET_DIR — one target, one pair of
// binaries, so the staged client is the one compiled from this tree's sources).
const explicitTui = flag("--tui-bin", process.env.AWUI_TUI_BIN ?? null);
const tuiName = `awui-tui${exe}`;
const tuiDefault = path.join(path.dirname(binary), tuiName);
const tuiBinary = explicitTui ?? (existsSync(tuiDefault) ? tuiDefault : null);

/** Whether a program (cargo, or a cargo subcommand's own binary) is installed here. */
function hasTool(name) {
  try {
    execFileSync(name, ["--version"], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
}

// The embed flow: build the client into the same target, then rebuild the server
// with AWUI_TUI_BINARY naming it, so the compiled one-binary carries its own
// client and a bare install materializes it on first `awui tui`. A packaging run
// is an explicit request, so this is on here by default; `--no-embed-tui` skips
// it, and a plain server build (no env) never compiles the client.
const embedTui = !has("--no-embed-tui") && !process.env.AWUI_SERVE_BIN;
if (!existsSync(binary) && !embedTui) {
  console.error(`no binary at ${binary}\nBuild one first: devenv shell -- cargo build --release -p awui-serve`);
  process.exit(1);
}

/** The version the binary reports (crates/awui-serve/build.rs reads the same file), so a package is named by what it answers with. */
const version = String(JSON.parse(readFileSync(path.join(root, "package.json"), "utf8")).version);

const debArch = (() => {
  const arch = triple.split("-")[0];
  if (arch === "x86_64") return "amd64";
  if (arch === "aarch64") return "arm64";
  throw new Error(`no Debian architecture for the triple ${triple}`);
})();

console.log(`packaging ${binary} for ${triple}`);

/**
 * Build the pair, the client first: the server's build bakes the finished client's bytes in (AWUI_TUI_EMBED reaches
 * awui-cli's build.rs), so on a cold target one command for both would embed nothing. Both commands select both
 * packages, so cargo picks the same dependency features each time and compiles nothing twice.
 * A caller-staged binary (AWUI_SERVE_BIN) is packaged as it is, and --no-embed-tui stages the sidecar unembedded.
 * Throws when the pair cannot be built: a package with half a pair is not a package.
 */
function buildPair() {
  if (!embedTui) return { server: binary, tui: tuiBinary };
  if (!hasTool("cargo")) {
    throw new Error(`no cargo here; a package needs the pair\nInstall Rust (docs/install.md), or run this inside \`devenv shell\``);
  }
  if (portable && !hasTool("cargo-zigbuild")) {
    throw new Error("--portable needs cargo-zigbuild: it is in this repo's devenv shell and in Arch's packages; elsewhere, `cargo install --locked cargo-zigbuild`");
  }
  // The profile follows the --binary location (a debug test-server build stays in target/debug), because the pair must
  // land exactly where binary and tuiDefault point or the staging below reads stale files.
  const profile = path.basename(path.dirname(binary)) === "debug" ? "dev" : "release";
  const build = [portable ? "zigbuild" : "build", "-p", "awui-serve", "-p", "awui-tui", "--profile", profile, ...(portable ? ["--target", `${triple}.${GLIBC_FLOOR}`] : [])];
  const env = { ...(portable ? portableEnv(targetDir, triple) : process.env), AWUI_TUI_EMBED: tuiDefault, AWUI_TUI_BINARY: tuiDefault };
  execFileSync(process.execPath, [path.join(import.meta.dirname, "zig-packages.mjs")], { stdio: "inherit" });
  for (const only of [["--bin", "awui-tui"], ["--bin", "awui-serve"]]) {
    console.log(`  cargo ${[...build, ...only].join(" ")}`);
    try {
      execFileSync("cargo", [...build, ...only], { cwd: root, stdio: "inherit", env });
    } catch (error) {
      throw new Error(`the pair build failed (${error.message?.split("\n")[0] ?? error})`);
    }
  }
  const missing = [binary, tuiDefault].filter((file) => !existsSync(file));
  if (missing.length > 0) throw new Error(`the pair build wrote no ${missing.join(" and no ")}`);
  // Said only when true: a slice from the client's middle is in the server.
  const client = readFileSync(tuiDefault);
  const middle = Math.floor(client.length / 2);
  if (!readFileSync(binary).includes(client.subarray(middle, middle + 4096))) throw new Error("the server was built without the terminal client inside it");
  return { server: binary, tui: tuiDefault };
}

const { server: stagedBinary, tui: packagedTui } = buildPair();
const tuiSource = packagedTui;

// What this package needs from the computer it runs on, read from the binaries themselves.
const facts = process.platform === "linux" ? [stagedBinary, ...(tuiSource ? [tuiSource] : [])].map(inspectBinary) : [];
if (portable) {
  const problem = facts.map(portableProblem).find(Boolean);
  if (problem) throw new Error(`not a portable build: ${problem}`);
}
const nixOnly = facts.some((fact) => fact?.nixOnly);
const glibc = facts.map((fact) => fact?.glibc).filter(Boolean).sort(compareVersions).at(-1) ?? null;
const needs = nixOnly
  ? "Runs only on this computer: it was linked against its /nix/store. Build a package for others with `npm run build:release`."
  : glibc ? `Needs a Linux with glibc ${glibc} or later (\`ldd --version\` shows yours).` : "";

const staging = path.join(tmpdir(), `awui-serve-package-${process.pid}`);
rmSync(staging, { recursive: true, force: true });
mkdirSync(path.join(staging, "awui-serve"), { recursive: true });
const staged = path.join(staging, "awui-serve", serverName);
copyFileSync(stagedBinary, staged);
const stagedTui = tuiSource ? path.join(staging, "awui-serve", tuiName) : null;
if (stagedTui) copyFileSync(tuiSource, stagedTui);

// Strip before measuring: the size gate is about what a person downloads. MSVC keeps a
// binary's symbols in a .pdb beside it, so there is nothing to strip on Windows.
if (!windows) {
  try {
    execFileSync("strip", [staged]);
  } catch {
    console.warn("strip is not available; the package carries debug symbols");
  }
}

const bytes = readFileSync(staged).length;
const mebibytes = (bytes / (1024 * 1024)).toFixed(2);
if (stagedTui) {
  console.log(`  sidecar  ${tuiName} staged (${(readFileSync(stagedTui).length / (1024 * 1024)).toFixed(2)} MiB${embedTui ? ", embedded" : ""})`);
}

const run = windows ? ".\\awui-serve.exe" : "./awui-serve";
writeFileSync(
  path.join(staging, "awui-serve", "README.md"),
  `# awui-serve ${version}

One binary, one port: the awui server and the web UI it serves.

    ${run} --port 4783
    ${run} tui            # the native terminal client
    ${run} tern           # awui in a Tern pane (needs Bun, or Node 22.19 or later)

The web bundle is inside the binary; there is no folder to keep beside it. State lives in
\`\$XDG_STATE_HOME/awui\`, settings in \`~/.config/awui/config.yml\`. Run \`awui doctor\` to
check this machine, or open the URL it prints — the first run serves loopback without a
sign-in and refuses remote peers until a password is set.
${stagedTui ? `\nThe terminal client \`${tuiName}\` sits beside this binary (and is also inside it); \`${run} tui\` or \`${run} install tui\` puts \`atui\` on your PATH.\n` : ""}
Built for ${triple}; stripped size ${mebibytes} MiB.${needs ? ` ${needs}` : ""}
`,
);

// The app icon is a raster PNG from design/, never the SVGs beside it: an SVG
// from another origin could run script, and .desktop icons want a fixed size
// anyway. render.mjs writes preview.png; this script scales a copy per size.
const ICON_SIZES = [128, 256, 512];
function iconPngs() {
  const source = path.join(root, "design", "icon", "preview.png");
  const dir = path.join(staging, "icons");
  mkdirSync(dir, { recursive: true });
  const written = [];
  let tool = null;
  for (const name of ["magick", "convert"]) {
    try {
      execFileSync(name, ["-version"], { stdio: "ignore" });
      tool = name;
      break;
    } catch {
      /* no ImageMagick here */
    }
  }
  if (!tool) return { dir, written, tool };
  for (const size of ICON_SIZES) {
    const out = path.join(dir, `awui-serve-${size}.png`);
    // preview.png is a wide banner (3840x1040), not a square: crop the centre
    // square first so the icon is not a squashed strip.
    execFileSync(tool, [source, "-gravity", "center", "-crop", "1040x1040+0+0", "+repage", "-resize", `${size}x${size}!`, out]);
    written.push([size, out]);
  }
  return { dir, written, tool };
}

/**
 * Free a port for a verify run, bounded: pick a random one, then probe it.
 * A listener would make the packaged server fail to bind.
 */
function freePort() {
  for (let attempt = 0; attempt < 20; attempt++) {
    const port = 4900 + Math.floor(Math.random() * 80);
    const server = net.createServer();
    try {
      server.listen(port, "127.0.0.1");
    } catch {
      continue;
    }
    return new Promise((resolve) => {
      server.once("listening", () => {
        server.close(() => resolve(port));
      });
      server.once("error", () => resolve(null));
    });
  }
  return null;
}

/**
 * Run a binary from an empty folder and check it serves the UI it carries.
 *
 * Done in one shell: a Node server started from here kept this process alive after the
 * check and hung the packaging run twice. A subshell that starts it, reads it with curl
 * and kills it has no event loop to leak.
 *
 * `runCmd` is the one shell line that starts the server, so the AppImage and the
 * plain binary verify through the same check.
 */
async function verifyBinary(label, runCmd, cwdBase) {
  const sandbox = path.join(staging, "run");
  for (const dir of ["state/awui", "config/awui", "ws"]) mkdirSync(path.join(sandbox, dir), { recursive: true });
  writeFileSync(path.join(sandbox, "config", "awui", "config.yml"), "");
  const script = path.join(sandbox, "check.sh");
  writeFileSync(
    script,
    `set -eu
cd "$1"
shift
PORT="$1" AWUI_CONFIG_DIR="" WORKSPACE_ROOTS="$2/ws" XDG_STATE_HOME="$2/state" XDG_CONFIG_HOME="$2/config" AWUI_HERDR=0 $3 >server.log 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
i=0
until curl -fsS "http://127.0.0.1:$1/api/health" >/dev/null 2>&1; do
  i=$((i+1))
  if [ $i -ge 100 ]; then echo "no health answer"; cat server.log; exit 1; fi
  sleep 0.2
done
root=$(curl -fsS -o page.html -w '%{http_code}' "http://127.0.0.1:$1/")
asset=$(grep -o '/assets/[A-Za-z0-9._-]*\\.js' page.html | head -1)
if [ -z "$asset" ]; then echo "no asset in the page"; exit 1; fi
asset_status=$(curl -fsS -o /dev/null -w '%{http_code}' "http://127.0.0.1:$1$asset")
echo "$root $asset $asset_status"
`,
  );
  const port = await freePort();
  if (!port) throw new Error("no free port for a verify run");
  const result = execFileSync("bash", [script, cwdBase, String(port), sandbox, runCmd], { encoding: "utf8" });
  const [rootStatus, asset, assetStatus] = result.trim().split(" ");
  if (rootStatus !== "200" || assetStatus !== "200") {
    throw new Error(`the ${label} did not serve its UI: ${result}\n${readFileSync(path.join(sandbox, "server.log"), "utf8")}`);
  }
  const page = readFileSync(path.join(sandbox, "page.html"));
  return { asset, pageBytes: page.length };
}

/**
 * The same check on Windows, which has no sh: started and killed from here. The packaging run ends
 * with process.exit, so the child cannot keep it alive.
 */
async function verifyOnWindows(program, folder) {
  const port = await freePort();
  if (!port) throw new Error("no free port for a verify run");
  const child = spawn(program, [], {
    cwd: folder,
    windowsHide: true,
    stdio: "ignore",
    env: { ...process.env, PORT: String(port), AWUI_CONFIG_DIR: "", WORKSPACE_ROOTS: path.join(folder, "ws"), XDG_STATE_HOME: path.join(folder, "state"), XDG_CONFIG_HOME: path.join(folder, "config"), AWUI_HERDR: "0" },
  });
  const exited = new Promise((resolve) => child.once("exit", resolve));
  try {
    const base = `http://127.0.0.1:${port}`;
    let healthy = false;
    for (let attempt = 0; attempt < 100 && !healthy; attempt++) {
      healthy = await fetch(`${base}/api/health`).then((answer) => answer.ok, () => false);
      if (!healthy) await new Promise((resolve) => setTimeout(resolve, 200));
    }
    if (!healthy) throw new Error("no health answer");
    const page = await (await fetch(`${base}/`)).text();
    const asset = page.match(/\/assets\/[A-Za-z0-9._-]*\.js/)?.[0];
    if (!asset || !(await fetch(base + asset)).ok) throw new Error(`the packaged binary did not serve its UI (${asset ?? "no asset in the page"})`);
    return { asset, pageBytes: page.length };
  } finally {
    // Its files stay locked until it is gone, and the staging folder is removed next.
    child.kill();
    await exited;
  }
}

const sha256 = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");

const appImageTool = (() => {
  for (const name of ["appimagetool", "appimagetool-x86_64.AppImage"]) {
    try {
      execFileSync(name, ["--version"], { stdio: "ignore" });
      return name;
    } catch {
      /* try the next */
    }
  }
  return null;
})();

const debTool = (() => {
  try {
    execFileSync("dpkg-deb", ["--version"], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
})();

if (!appImageTool && wantAppImage) {
  console.error("no appimagetool: run this inside `nix shell nixpkgs#appimagetool -c`");
  process.exit(1);
}
if (!debTool && wantDeb) {
  console.error("no dpkg-deb: run this inside `nix shell nixpkgs#dpkg -c`");
  process.exit(1);
}

// A Nix-linked package says so in its name: on any other computer it fails with an error that names no cause.
const name = `awui-serve-${version}-${triple}${nixOnly ? "-nix-only" : ""}`;
const archive = path.join(outDir, `${name}${windows ? ".zip" : ".tar.gz"}`);
mkdirSync(outDir, { recursive: true });
rmSync(archive, { force: true });
// Windows's own tar by its full path: it writes a .zip, and Git's GNU tar, which may come first on
// PATH, reads `C:` as the name of another computer.
if (windows) execFileSync(path.join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe"), ["-a", "-cf", archive, "-C", path.join(staging, "awui-serve"), "."]);
else execFileSync("tar", ["-czf", archive, "-C", path.join(staging, "awui-serve"), "."]);
console.log(`  wrote ${archive} (${(readFileSync(archive).length / (1024 * 1024)).toFixed(2)} MiB)`);

/** The one .desktop file, shared by the AppImage and the deb. */
function desktopFile(execLine) {
  return `[Desktop Entry]
Type=Application
Name=awui
GenericName=Agent web UI
Comment=One binary, one port: the awui server and the web UI it serves
Exec=${execLine}
Icon=awui-serve
Terminal=false
Categories=Development;Utility;
Keywords=agent;coding;ai;pi;llm;
StartupNotify=false
`;
}

// Neither is of any use on the one computer a Nix-linked binary runs on, so they are built from it only when asked for.
let appImagePath = null;
if (appImageTool && (wantAppImage || !nixOnly)) {
  // The AppDir: bin/awui-serve, usr/share icons, the .desktop at the root.
  const appDir = path.join(staging, "AppDir");
  mkdirSync(path.join(appDir, "usr", "share", "icons", "hicolor", "scalable", "apps"), { recursive: true });
  for (const size of ICON_SIZES) mkdirSync(path.join(appDir, "usr", "share", "icons", "hicolor", `${size}x${size}`, "apps"), { recursive: true });
  mkdirSync(path.join(appDir, "usr", "bin"), { recursive: true });
  copyFileSync(staged, path.join(appDir, "usr", "bin", "awui-serve"));
  if (stagedTui) copyFileSync(stagedTui, path.join(appDir, "usr", "bin", tuiName));
  const icons = iconPngs();
  if (icons.written.length === 0) console.warn("no ImageMagick: the AppDir carries no icons");
  for (const [size, png] of icons.written) copyFileSync(png, path.join(appDir, "usr", "share", "icons", "hicolor", `${size}x${size}`, "apps", "awui-serve.png"));
  // The scalable slot takes the largest PNG when no SVG exists: .desktop Icon=
  // names resolve through the theme, and a PNG there is legal.
  if (icons.written.length > 0) copyFileSync(icons.written.at(-1)[1], path.join(appDir, "usr", "share", "icons", "hicolor", "scalable", "apps", "awui-serve.png"));
  // The AppImage's own icon is made from the one at the top level.
  if (icons.written.length > 0) copyFileSync(icons.written.at(-1)[1], path.join(appDir, "awui-serve.png"));
  writeFileSync(path.join(appDir, "awui-serve.desktop"), desktopFile("usr/bin/awui-serve --port 4783"));

  // AppRun execs the binary with its own folder on PATH so a person can also run
  // it by name from a terminal while the AppImage is mounted.
  // It adds no --port: one before the arguments would hide a command (`tui`), and the port in config.yml.
  const apprun = `#!/bin/sh
HERE=$(dirname "$(readlink -f "$0")")
export PATH="$HERE/usr/bin:$PATH"
exec "$HERE/usr/bin/awui-serve" "$@"
`;
  writeFileSync(path.join(appDir, "AppRun"), apprun, { mode: 0o755 });

  // FUSE is often missing in containers and CI: --appimage-extract-and-run
  // mounts nothing, so it is the flag a headless box needs. -g keeps
  // appimagetool from needing a root-owned mksquashfs.
  const appImage = path.join(outDir, `${name}.AppImage`);
  rmSync(appImage, { force: true });
  const toolArgs = ["--comp", "zstd", "-g", appDir, appImage];
  if (extractAndRun) toolArgs.unshift("--appimage-extract-and-run");
  execFileSync(appImageTool, toolArgs, { stdio: "inherit" });
  appImagePath = appImage;
  console.log(`  wrote ${appImage} (${(readFileSync(appImage).length / (1024 * 1024)).toFixed(2)} MiB)`);
}

let debPath = null;
if (debTool && (wantDeb || !nixOnly)) {
  // The package tree: control, /usr/bin, the systemd user unit, the desktop file.
  const debRoot = path.join(staging, "deb");
  for (const dir of ["DEBIAN", "usr/bin", "usr/share/applications", "usr/share/icons/hicolor/512x512/apps", "usr/lib/systemd/user"]) {
    mkdirSync(path.join(debRoot, dir), { recursive: true });
  }
  copyFileSync(staged, path.join(debRoot, "usr", "bin", "awui-serve"));
  if (stagedTui) copyFileSync(stagedTui, path.join(debRoot, "usr", "bin", tuiName));
  writeFileSync(path.join(debRoot, "usr", "share", "applications", "awui-serve.desktop"), desktopFile("/usr/bin/awui-serve --port 4783"));
  writeFileSync(
    path.join(debRoot, "usr", "lib", "systemd", "user", "awui.service"),
    `# awui as a systemd user service, from the awui-serve .deb.
# One binary: the server and the web UI it carries. Port and login come from
# ~/.config/awui/config.yml; no Environment= here would override it.

[Unit]
Description=awui: the web UI for Pi, omp, Hermes, and Claude Code
# No config yet: skip instead of restart-looping.
ConditionPathExists=%h/.config/awui/config.yml

[Service]
ExecStart=/usr/bin/awui-serve
# The user's PATH, so the agents' own tools (git, rg, ...) are found.
Environment="PATH=%h/.local/bin:%h/.nix-profile/bin:/usr/local/bin:/usr/bin"
# SIGTERM is a clean exit, so on-failure would leave it dead after a stray kill.
Restart=always
RestartSec=5
# 78 = bad settings (HOST=0.0.0.0 without a login, say): stop and say why in the journal.
RestartPreventExitStatus=78

[Install]
WantedBy=default.target
`,
  );
  writeFileSync(
    path.join(debRoot, "DEBIAN", "control"),
    `Package: awui-serve
Version: ${version}
Section: web
Priority: optional
Architecture: ${debArch}
${glibc && !nixOnly ? `Depends: libc6 (>= ${glibc})\n` : ""}Maintainer: Drishal <drishal@drishal.dev>
Description: One binary, one port: the awui server and the web UI it serves.
 The Rust server (awui-serve) serves the awui agent web UI with the web
 bundle baked into the binary: no Node, no dist folder beside it. State
 lives in $XDG_STATE_HOME/awui, settings in ~/.config/awui/config.yml.
 Ships a systemd user unit (awui.service) and a .desktop file.
`,
  );
  debPath = path.join(outDir, `${name}.deb`);
  rmSync(debPath, { force: true });
  // --root-owner-group: an unprivileged build would otherwise own every file
  // root:root 0/0, which dpkg records as the build user's name instead.
  execFileSync("dpkg-deb", ["--build", "--root-owner-group", debRoot, debPath], { stdio: "inherit" });
  console.log(`  wrote ${debPath} (${(readFileSync(debPath).length / (1024 * 1024)).toFixed(2)} MiB)`);
}

console.log("  verifying it runs from an empty folder");
const runs = [];
try {
  if (!skipVerify) {
    // 1. The tarball's plain binary, the way a person unpacks and runs it.
    const sandbox = path.join(staging, "run");
    for (const dir of ["state/awui", "config/awui", "ws"]) mkdirSync(path.join(sandbox, dir), { recursive: true });
    copyFileSync(staged, path.join(sandbox, serverName));
    if (windows) runs.push(["packaged binary", serverName, sandbox, await verifyOnWindows(path.join(sandbox, serverName), sandbox)]);
    else runs.push(["tarball binary", "./awui-serve", sandbox, await verifyBinary("tarball binary", "./awui-serve", sandbox)]);

    // 2. The AppImage, from an empty folder, with the flag a FUSE-less box needs.
    if (appImagePath) {
      const appImageRun = path.join(staging, "run-appimage");
      mkdirSync(appImageRun, { recursive: true });
      copyFileSync(appImagePath, path.join(appImageRun, path.basename(appImagePath)));
      chmodSync(path.join(appImageRun, path.basename(appImagePath)), 0o755);
      const cmd = `./${path.basename(appImagePath)}${extractAndRun ? " --appimage-extract-and-run" : ""}`;
      runs.push(["AppImage", cmd, appImageRun, await verifyBinary("AppImage", cmd, appImageRun)]);
    }

    // 3. The deb's binary, extracted with dpkg-deb -x and run the same way.
    if (debPath) {
      const debExtract = path.join(staging, "run-deb");
      mkdirSync(debExtract, { recursive: true });
      execFileSync("dpkg-deb", ["-x", debPath, debExtract]);
      chmodSync(path.join(debExtract, "usr", "bin", "awui-serve"), 0o755);
      runs.push(["deb binary", "./usr/bin/awui-serve", debExtract, await verifyBinary("deb binary", "./usr/bin/awui-serve", debExtract)]);
    }

    const digest = sha256(archive);
    console.log(`packaged ${archive}`);
    console.log(`  binary   ${mebibytes} MiB stripped`);
    if (stagedTui) console.log(`  sidecar  ${tuiName} (${embedTui ? "embedded and " : ""}staged beside awui-serve)`);
    console.log(`  sha256   ${digest}`);
    writeFileSync(`${archive}.sha256`, `${digest}  ${path.basename(archive)}\n`);
    for (const artifact of [appImagePath, debPath]) {
      if (artifact) {
        const artifactDigest = sha256(artifact);
        writeFileSync(`${artifact}.sha256`, `${artifactDigest}  ${path.basename(artifact)}\n`);
        console.log(`  sha256   ${artifactDigest}  ${path.basename(artifact)}`);
      }
    }
    if (needs) console.log(`  ${nixOnly ? "WARNING  " : "needs    "}${needs}`);
    for (const [label, , , served] of runs) {
      console.log(`  verified the ${label} serves its own UI from an empty folder: a ${served.pageBytes}-byte page and ${served.asset}`);
    }
  }
} finally {
  // Windows keeps a folder locked for a moment after the processes that ran in it are gone.
  rmSync(staging, { recursive: true, force: true, maxRetries: 25, retryDelay: 200 });
}
// Everything this script started is done; leaving is the point of a build step.
process.exit(0);
