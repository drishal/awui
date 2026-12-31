// Write one version into every file that states it: the npm packages, both Rust workspaces, and their lock files, which
// the package builds do not let cargo rewrite (tests/unit/versions.test.ts checks that they agree).
//
// Usage: node scripts/set-version.mjs <version>          a release or a test release: 0.2.0, 0.2.0-rc.1
//        node scripts/set-version.mjs --edge <commit>    the build CI makes of a commit: 0.1.0-edge.g<commit>, so that
//                                                        `awui update edge` can tell one from the next
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const [first, commit] = process.argv.slice(2);
const current = String(JSON.parse(readFileSync(path.join(root, "package.json"), "utf8")).version);
// The g, as git describe writes it, keeps a commit of digits alone from reading as a number, which may not start with 0.
const version = first === "--edge" ? `${current.split("-")[0]}-edge.g${(commit ?? "").slice(0, 9)}` : (first ?? "");
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$/.test(version) || (first === "--edge" && !/^[0-9a-f]{9,40}$/.test(commit ?? ""))) {
  console.error("usage: node scripts/set-version.mjs <version> | --edge <commit>");
  process.exit(1);
}

/** Replace what `pattern` finds (Windows checks files out with \r\n); one it finds nothing in must not be skipped quietly. */
const edit = (file, pattern) => {
  const from = readFileSync(path.join(root, file), "utf8");
  if (!from.match(pattern)) throw new Error(`no version found in ${file}`);
  writeFileSync(path.join(root, file), from.replace(pattern, (_, before) => `${before}"${version}"`));
};
for (const file of ["package.json", "vendor/tern/package.json"]) edit(file, /^( {2}"version": )"[^"]+"/m);
// The package's own two entries, which come before any dependency's.
edit("package-lock.json", /^( {2}"version": )"[^"]+"/m);
edit("package-lock.json", /("packages": \{\r?\n {4}"": \{\r?\n {6}"name": "[^"]+",\r?\n {6}"version": )"[^"]+"/);
for (const file of ["Cargo.toml", "crates/awui-rune/Cargo.toml"]) edit(file, /^(version = )"[^"]+"/m);
for (const file of ["Cargo.lock", "crates/awui-rune/Cargo.lock"]) edit(file, /^(name = "awui-[^"]+"\r?\nversion = )"[^"]+"/gm);
console.log(version);
