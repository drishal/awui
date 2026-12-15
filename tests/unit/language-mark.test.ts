// The web twin of `code_ui.rs`'s language_mark cases: the same marks for the same paths.
import { describe, expect, test } from "vitest";
import { extensionOf, languageMarkOf } from "../../src/web/language-mark.js";

describe("languageMarkOf", () => {
  test("marks the languages the map knows, with the full name", () => {
    expect(languageMarkOf("src/app.ts")).toEqual({ mark: "TS", name: "TypeScript", small: false });
    expect(languageMarkOf("readme.md")).toEqual({ mark: "MD", name: "Markdown", small: false });
    expect(languageMarkOf("a/b/main.rs")).toEqual({ mark: "RS", name: "Rust", small: false });
    expect(languageMarkOf("package.json")).toEqual({ mark: "{}", name: "JSON", small: false });
    expect(languageMarkOf("style.scss")).toEqual({ mark: "CSS", name: "CSS", small: false });
    expect(languageMarkOf("deploy.yaml")).toEqual({ mark: "YAML", name: "YAML", small: true });
    expect(languageMarkOf("index.html")).toEqual({ mark: "HTML", name: "HTML", small: true });
  });

  test("reads a whole file name that speaks a language", () => {
    expect(languageMarkOf("Makefile")).toEqual({ mark: "SH", name: "Shell", small: false });
    expect(languageMarkOf("cfg/.bashrc")).toEqual({ mark: "SH", name: "Shell", small: false });
  });

  test("is case-insensitive and case-stable", () => {
    expect(languageMarkOf("README.MD")?.mark).toBe("MD");
    expect(languageMarkOf("App.TS")?.mark).toBe("TS");
  });

  test("returns null for an extension no mark knows (the generic tile shows)", () => {
    expect(languageMarkOf("cargo.toml")).toBeNull();
    expect(languageMarkOf("flake.lock")).toBeNull();
    expect(languageMarkOf("LICENSE")).toBeNull();
  });
});

describe("extensionOf", () => {
  test("keeps the dot, lowercased", () => {
    expect(extensionOf("a/b/c.TOML")).toBe(".toml");
    expect(extensionOf(".toml")).toBeNull();
    expect(extensionOf("name.")).toBeNull();
    expect(extensionOf("plain")).toBeNull();
  });
});
