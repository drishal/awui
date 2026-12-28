// The release carries one version and the build one oldest Rust, each written in several files: they move together.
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
