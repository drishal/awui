import { CHIP_KEYS, currentThemeKey, entryInfo, optionLook, schemeKey, themeFileName, themeOptions, type ThemeOption } from "../../../src/web/themes.js";
import type { ThemeEntry, ThemeList } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const entry = (over: Partial<ThemeEntry> = {}): ThemeEntry => ({ id: "gruvbox-dark", name: "Gruvbox Dark", polarity: "dark", palette: { base00: "#282828" }, vars: { "--bg": "#282828" }, themeColor: "#282828", fonts: {}, readOnly: false, ...over });
const list = (themes: ThemeEntry[]): ThemeList => ({ themes, selected: null, writable: true, max: 100 });
const option = (key: "system" | "light" | "dark" | "scheme" | "base16"): ThemeOption => ({ key, label: key, theme: key === "scheme" ? "base16" : key, themeScheme: null });
const schemes = [entry(), entry({ id: null, name: "Stylix", readOnly: true, themeColor: null, polarity: "light" }), entry({ id: "linked", name: "Linked", readOnly: true, fonts: { sans: "Inter", mono: "Mono" } }), entry({ id: "broken", problem: "no palette" })];
const names = ["Nord", "Stylix: My Scheme!", "!!!", "", "  --A__B--  ", "a  b", "a—b", "Mötley Crüe", "Straße", "東京", "🎨 Theme 🎨", "A1 B2", "a-b_c/d", "MiXeD CaSe", "İSTANBUL", "already.yml"];
const cases: Array<[string, unknown[]]> = [
  ...(["nord", null] as const).map((id): [string, unknown[]] => ["schemeKey", [id]]),
  ["schemeKey", [""]],
  ["themeOptions", [null]],
  ["themeOptions", [list([])]],
  ["themeOptions", [list(schemes)]],
  ["themeOptions", [list([entry({ id: null, readOnly: false })])]],
  ["themeOptions", [list([entry({ id: "only-broken", problem: "" })])]],
  ...(["system", "light", "dark", "scheme"] as const).map((mode): [string, unknown[]] => ["currentThemeKey", [{ theme: "base16", themeScheme: "gruvbox-dark" }, mode]]),
  ["currentThemeKey", [null, "system"]],
  ["currentThemeKey", [undefined, "scheme"]],
  ["currentThemeKey", [{ theme: "dark", themeScheme: null }, "scheme"]],
  ["currentThemeKey", [{ theme: "dark", themeScheme: "nord" }, "light"]],
  ["entryInfo", [entry()]],
  ["entryInfo", [entry({ id: null, themeColor: null, polarity: "light", fonts: { sans: "Inter" }, vars: {} })]],
  ["entryInfo", [entry({ id: "mono", fonts: { mono: "IBM Plex Mono" } })]],
  ...(["system", "light", "dark"] as const).map((key): [string, unknown[]] => ["optionLook", [option(key)]]),
  ["optionLook", [{ ...option("scheme"), themeScheme: "x", entry: entry({ id: "x" }) }]],
  ["optionLook", [{ ...option("scheme"), entry: entry({ id: null }) }]],
  ["chipKeys", []],
  ...names.map((name): [string, unknown[]] => ["themeFileName", [{ id: null, name }]]),
  ["themeFileName", [{ id: "nord", name: "A completely different name" }]],
  ["themeFileName", [{ id: "", name: "Named theme" }]],
];
export const golden: GoldenModule = { name: "themes", fns: { schemeKey, themeOptions, currentThemeKey, entryInfo, optionLook, chipKeys: () => CHIP_KEYS, themeFileName } as unknown as Record<string, Fn>, cases };
