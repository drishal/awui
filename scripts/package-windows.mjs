// The Windows installer: awui-<version>-windows-x64-setup.exe and its SHA-256, holding the server (as `awui.exe`, the
// command), the terminal client and the desktop app. packaging/windows/awui.iss says what it does on a computer.
//
// Usage: npm.cmd run build:installer      (after `npm.cmd run build:binary`, whose two programs it takes)
//   ISCC            Inno Setup 7's compiler, when it is not in one of its usual folders
//   AWUI_RUNE_BIN   a desktop app that is already built, packed as it is
//
// The installer is not signed, so Windows SmartScreen warns about it until awui has a certificate (docs/install.md).
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

if (process.platform !== "win32") {
  console.error("the Windows installer is built on Windows");
  process.exit(1);
}
const root = path.resolve(import.meta.dirname, "..");
const out = path.join(root, "dist", "packages");
const version = String(JSON.parse(readFileSync(path.join(root, "package.json"), "utf8")).version);
const release = path.join(path.resolve(root, process.env.CARGO_TARGET_DIR ?? "target"), "release");

const inno = [process.env.ISCC, ...[process.env.ProgramFiles, process.env["ProgramFiles(x86)"], path.join(process.env.LOCALAPPDATA ?? "", "Programs")].map((dir) => dir && path.join(dir, "Inno Setup 7", "ISCC.exe"))]
  .find((file) => file && existsSync(file));
if (!inno) throw new Error("no Inno Setup 7 here: install it from https://jrsoftware.org/isdl.php, or name its ISCC.exe in ISCC");

let app = process.env.AWUI_RUNE_BIN;
if (!app) {
  const crate = path.join(root, "crates", "awui-rune");
  const target = path.join(crate, "target");
  execFileSync(process.execPath, [path.join(import.meta.dirname, "zig-packages.mjs")], { stdio: "inherit" });
  execFileSync("cargo", ["build", "--release", "--locked"], { cwd: crate, stdio: "inherit", env: { ...process.env, CARGO_TARGET_DIR: target } });
  app = path.join(target, "release", "awui-rune.exe");
}

const files = mkdtempSync(path.join(tmpdir(), "awui-installer-"));
try {
  for (const [from, name] of [[path.join(release, "awui-serve.exe"), "awui.exe"], [path.join(release, "awui-tui.exe"), "awui-tui.exe"], [app, "awui-rune.exe"]]) {
    if (!existsSync(from)) throw new Error(`no ${from}: run \`npm.cmd run build:binary\` first`);
    // A fresh Windows has no Visual C++ runtime, so a program that asks for one would not start there
    // (.cargo/config.toml builds it in).
    if (/vcruntime140\w*\.dll/i.test(readFileSync(from).toString("latin1"))) throw new Error(`${from} needs the Visual C++ runtime, which a fresh Windows does not have`);
    copyFileSync(from, path.join(files, name));
  }
  // Windows compares four plain numbers: 0.2.0-rc.1 is 0.2.0.0 there.
  const numeric = `${version.split(/[-+]/)[0]}.0`;
  mkdirSync(out, { recursive: true });
  execFileSync(inno, ["/Qp", `/DVersion=${version}`, `/DNumeric=${numeric}`, `/DFiles=${files}`, `/DOut=${out}`, path.join(root, "packaging", "windows", "awui.iss")], { stdio: "inherit" });
} finally {
  rmSync(files, { recursive: true, force: true });
}

const name = `awui-${version}-windows-x64-setup.exe`;
const installer = readFileSync(path.join(out, name));
const digest = createHash("sha256").update(installer).digest("hex");
writeFileSync(path.join(out, `${name}.sha256`), `${digest}  ${name}\n`);
console.log(`wrote ${path.join(out, name)} (${(installer.length / (1024 * 1024)).toFixed(1)} MiB)\n  sha256   ${digest}`);
