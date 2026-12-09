import { BASE16_KEYS, BASE24_KEYS, buildThemeVars, cleanSchemeName, contrast, FONT_NAME, HEX_COLOR, luminance, polarityOf, schemeToYaml, type Scheme } from "../../../src/shared/theme-scheme.js";
import type { Fn, GoldenModule } from "./types.js";

const colors = ["#000000", "#ffffff", "#001122", "#112233", "#223344", "#556677", "#8899aa", "#c0c5ce", "#dfe1e8", "#eff1f5", "#bf616a", "#d08770", "#ebcb8b", "#a3be8c", "#96b5b4", "#8fa1b3", "#b48ead", "#ab7967"];
const ocean = Object.fromEntries(BASE16_KEYS.map((key, index) => [key, colors[index]!]));
const lightColors = ["#fafafa", "#f0f0f0", "#e0e0e0", "#a0a1a7", "#696c77", "#383a42", "#202227", "#090a0b", "#e45649", "#986801", "#c18401", "#50a14f", "#0184bc", "#4078f2", "#a626a4", "#986801"];
const light = Object.fromEntries(BASE16_KEYS.map((key, index) => [key, lightColors[index]!]));
const scheme = (name: string, polarity: "dark" | "light", palette: Record<string, string>, fonts: Scheme["fonts"] = {}): Scheme => ({ name, polarity, palette, fonts });
const base24 = { ...ocean, base16: "#5588FF", base12: "#ff6655", base14: "#60b060" };
const schemes = [
  scheme("Legacy Ocean", "dark", ocean),
  scheme("Test Base16 Light", "light", light),
  scheme("Test Base24 Light", "light", { ...light, base16: "#5588ff", base17: "#c040c0" }),
  scheme("Fallback brights", "dark", base24, { sans: "Google Sans", mono: "CommitMonoFixed Nerd Font" }),
  scheme("Contrast repair", "dark", { ...ocean, base05: "#1a2a3a", base04: "#222222", base0D: "#101010", base08: "#ffffff" }),
  scheme("Flat", "light", Object.fromEntries(BASE16_KEYS.map((key) => [key, "#fafafa"]))),
  scheme("Black flat", "dark", Object.fromEntries(BASE16_KEYS.map((key) => [key, "#000000"]))),
  scheme("Bad<script> Ⅻ 😀", "dark", { ...ocean, base16: "#AABBCC" }, { sans: "Google Sans-2", mono: "bad;font" }),
  scheme("😀😀😀", "light", light, { sans: "", mono: "x\".body{}" }),
];
const cases: Array<[string, unknown[]]> = [
  ["schemeKeys", []],
  ...["", "simple", " Bad<script> Ⅻ 😀 ", "a.b_(c)-123", "x".repeat(61), `${"😀".repeat(30)}x`, "\u00a0 padded \ufeff", "½ Ⅻ 日"].map((name): [string, unknown[]] => ["cleanSchemeName", [name]]),
  ...["#000000", "#ffffff", "#808080", "#001122", "#bf616a"].map((color): [string, unknown[]] => ["luminance", [color]]),
  ...[["#000000", "#ffffff"], ["#ffffff", "#000000"], ["#bf616a", "#001122"], ["#001122", "#c0c5ce"], ["#fafafa", "#383a42"]].map((args): [string, unknown[]] => ["contrast", args]),
  ...["#000000", "#808080", "#ffffff", "#fafafa"].map((color): [string, unknown[]] => ["polarityOf", [color]]),
  ...["000000", "#aBcD09", "#abcd0", "#abcdegg", "", "#00112233", "#１２３４５６"].map((value): [string, unknown[]] => ["isHexColor", [value]]),
  ...["Google Sans", "x", "", "a".repeat(64), "a".repeat(65), "bad;font", "abc_def", "a😀", " x "].map((value): [string, unknown[]] => ["isFontName", [value]]),
  ...schemes.flatMap((value): Array<[string, unknown[]]> => [["buildThemeVars", [value]], ["schemeToYaml", [value]]]),
];
export const golden: GoldenModule = {
  name: "theme-scheme",
  fns: {
    schemeKeys: () => ({ base16: BASE16_KEYS, base24: BASE24_KEYS }),
    cleanSchemeName, luminance, contrast, polarityOf, buildThemeVars, schemeToYaml,
    isHexColor: (value: string) => HEX_COLOR.test(value),
    isFontName: (value: string) => FONT_NAME.test(value),
  } as unknown as Record<string, Fn>, cases,
};
