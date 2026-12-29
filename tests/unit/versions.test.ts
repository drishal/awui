// The release carries one version and the build one oldest Rust, each written in several files: they move together.
// So do the crates Rune shares and its own Cargo.lock, which the root workspace's builds never check.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (file: string) => readFileSync(new URL(`../../${file}`, import.meta.url), "utf8");
const json = (file: string) => (JSON.parse(read(file)) as { version: string }).version;
const toml = (file: string, key: string) => new RegExp(`^${key} = "(.+)"$`, "m").exec(read(file))?.[1];

describe("the versions this repository states", () => {
  it("are one release version across the npm packages and both Rust workspaces", () => {
    const version = json("package.json");
    expect(json("package-lock.json")).toBe(version);
    expect(json("vendor/tern/package.json")).toBe(version);
    expect(toml("Cargo.toml", "version")).toBe(version);
    expect(toml("crates/awui-rune/Cargo.toml", "version")).toBe(version);
  });

  it("are one oldest Rust, in both workspaces and in the install guide", () => {
    const rust = toml("Cargo.toml", "rust-version");
    expect(toml("crates/awui-rune/Cargo.toml", "rust-version")).toBe(rust);
    expect(read("docs/install.md")).toContain(`Rust ${rust}`);
  });
});

describe("Rune's Cargo.lock", () => {
  // A stale one is rewritten by the next build of Rune, and then stands in the way of a `git pull`.
  it("lists what each crate it shares with the root workspace depends on", () => {
    const locked = [...read("crates/awui-rune/Cargo.lock").matchAll(/^name = "(awui-[^"]+)"\nversion = "[^"]+"(?:\ndependencies = \[\n([^\]]*)\])?/gm)].filter(([, name]) => name !== "awui-rune");
    expect(locked.length).toBeGreaterThan(5);
    const names = (found: Iterable<RegExpMatchArray>) => [...new Set([...found].map((match) => match[1]))].sort();
    for (const [, crate, dependencies = ""] of locked) {
      // Never a shared crate's dev-dependencies; an optional one is there only when something turns it on.
      const lines = read(`crates/${crate}/Cargo.toml`).split(/^(?=\[)/m).filter((table) => /^\[(target\..+\.)?dependencies\]/.test(table)).join("\n").split("\n");
      const stated = (optional: boolean) => names(lines.filter((line) => line.includes("optional = true") === optional).join("\n").matchAll(/^([\w-]+)(?:\.\w+)? *=/gm));
      const found = names(dependencies.matchAll(/^ "([^" ]+)/gm)).filter((name) => !stated(true).includes(name));
      expect(found, `${crate}: build Rune and commit crates/awui-rune/Cargo.lock`).toEqual(stated(false));
    }
  });
});
