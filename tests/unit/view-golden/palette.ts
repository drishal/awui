import { isPaletteKey, rankItems, type PaletteItem } from "../../../src/web/palette.js";
import type { GoldenModule } from "./types.js";

const item = (id: string, section: string, label: string, more: Record<string, unknown> = {}): PaletteItem => ({ id, section, label, run: () => {}, ...more });
const items = [
  item("new", "Actions", "New chat"), item("compact", "Actions", "Compact context"),
  item("s1", "Sessions", "Fix the waybar", { hint: "dotfiles", keywords: "omp" }),
  item("s2", "Sessions", "Old idea", { searchOnly: true, hint: "notes" }),
  item("m1", "Model", "Claude Opus 5.5", { hint: "anthropic", keywords: "anthropic/opus-5-5", searchOnly: true }),
  item("t1", "Theme", "Theme: Dark", { searchOnly: true }),
  item("code", "Actions", "Code: Save File"), item("chat", "Actions", "Chat Settings"),
  item("unicode", "Actions", "已読 読む 😀", { hint: "日本語" }),
];
const cases: Array<[string, unknown[]]> = [
  ...["", " ", "c", "chat", "dotfiles", "opus55", "model anthropic", "theme dark", "old", "zzz", "code", "Chat", "new chat", "newchat", "settings", "actions settings", "action chat settings", "日本語", "已読", "gpt", "theme", "WAYBAR"].map((query): [string, unknown[]] => ["rankItems", [items, query, 60]]),
  ...[0, 1, 2, 3, 4, 100].map((limit): [string, unknown[]] => ["rankItems", [items, "c", limit]]),
  ...["Actions", "Sessions"].flatMap((section): Array<[string, unknown[]]> => [[], [item("x", section, "Alpha")]].map((rows) => ["rankItems", [rows, "", 60]])),
  ...["k", "K", "j", ""].flatMap((key): Array<[string, unknown[]]> => [false, true].flatMap((mac) => ([[true, false, false, false], [false, true, false, false], [true, true, false, false], [true, false, true, false], [true, false, false, true], [false, false, false, false]] as boolean[][]).map((mods): [string, unknown[]] => ["isPaletteKey", [{ key, ctrlKey: mods[0], metaKey: mods[1], altKey: mods[2], shiftKey: mods[3] }, mac]]))),
];
export const golden: GoldenModule = { name: "palette", fns: { rankItems, isPaletteKey }, cases };
