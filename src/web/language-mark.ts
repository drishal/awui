// The file viewer header's leading mark, the web twin of `code_ui.rs`'s `language_mark` +
// `extension_of` (lane FILES-A): a 2–3 letter monogram tile for a language the app recognises
// (`RS`, `MD`, `{}` for JSON), or — for an extension no mark knows — the generic file glyph with
// the raw extension text beside it (`.toml`), never a guessed icon. `small` says the mark is a
// 4+-character word (`HTML`, `YAML`) that needs the smaller mono face to fit the 20 px tile.

export interface LanguageMark {
  /** The tile's short text (`RS`, `MD`, `{}`, `HTML`). */
  mark: string;
  /** The language's full name, for the tooltip and the accessible name. */
  name: string;
  /** A 4+-character mark takes the smaller mono face. */
  small: boolean;
}

/** Extensions of one language family, keyed as `highlight.ts`'s `EXT` spell them. */
const BY_EXTENSION: Record<string, [string, string]> = {
  ts: ["TS", "TypeScript"], mts: ["TS", "TypeScript"], cts: ["TS", "TypeScript"],
  tsx: ["TS", "TypeScript React"],
  js: ["JS", "JavaScript"], mjs: ["JS", "JavaScript"], cjs: ["JS", "JavaScript"],
  jsx: ["JS", "JavaScript React"],
  json: ["{}", "JSON"], jsonc: ["{}", "JSON"], json5: ["{}", "JSON"],
  py: ["PY", "Python"], pyi: ["PY", "Python"],
  rs: ["RS", "Rust"],
  go: ["GO", "Go"],
  c: ["C", "C"], h: ["C", "C"],
  cc: ["C++", "C++"], cpp: ["C++", "C++"], hpp: ["C++", "C++"], cxx: ["C++", "C++"],
  java: ["JAVA", "Java"],
  kt: ["KT", "Kotlin"], kts: ["KT", "Kotlin"],
  swift: ["SWIFT", "Swift"],
  cs: ["C#", "C#"],
  scala: ["SC", "Scala"],
  dart: ["DART", "Dart"],
  zig: ["ZIG", "Zig"],
  sh: ["SH", "Shell"], bash: ["SH", "Shell"], zsh: ["SH", "Shell"], fish: ["SH", "Shell"], envrc: ["SH", "Shell"],
  nix: ["NIX", "Nix"],
  yml: ["YAML", "YAML"], yaml: ["YAML", "YAML"],
  css: ["CSS", "CSS"], scss: ["CSS", "CSS"], less: ["CSS", "CSS"],
  html: ["HTML", "HTML"], htm: ["HTML", "HTML"],
  xml: ["XML", "XML"],
  vue: ["VUE", "Vue"],
  svelte: ["SVE", "Svelte"],
  sql: ["SQL", "SQL"],
  lua: ["LUA", "Lua"],
  rb: ["RB", "Ruby"],
  md: ["MD", "Markdown"], markdown: ["MD", "Markdown"], mdx: ["MD", "Markdown"],
};

/** Whole file names that speak a language (the same cases `highlight.ts`'s `NAMES` knows). */
const BY_NAME: Record<string, [string, string]> = {
  makefile: ["SH", "Shell"],
  dockerfile: ["SH", "Shell"],
  justfile: ["SH", "Shell"],
  ".bashrc": ["SH", "Shell"],
  ".zshrc": ["SH", "Shell"],
};

/** The mark for `path`'s language, or null when no mark knows it (the generic tile shows). */
export function languageMarkOf(path: string): LanguageMark | null {
  const name = (path.split("/").pop() ?? path).toLowerCase();
  const hit = BY_NAME[name] ?? (name.includes(".") ? BY_EXTENSION[name.slice(name.lastIndexOf(".") + 1)] : undefined);
  if (!hit) return null;
  const [mark, language] = hit;
  return { mark, name: language, small: mark.length > 3 };
}

/** The path's extension with its dot, lowercased (`.toml`); null for a name without one. */
export function extensionOf(path: string): string | null {
  const name = path.split("/").pop() ?? path;
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return null;
  return name.slice(dot).toLowerCase();
}
