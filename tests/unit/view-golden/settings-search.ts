import { matchSettings, type SettingsSectionText } from "../../../src/web/settings-search.js";
import type { Fn, GoldenModule } from "./types.js";
const sections: SettingsSectionText[] = [
  { id: "device", label: "This device", rows: [{ key: "pair", text: "Other devices Open awui on a phone by scanning a code. Pair phone Sign out" }, { key: "notify", text: "Notifications When a run finishes, fails, or asks for an answer." }] },
  { id: "look", label: "Appearance", rows: [{ key: "theme", text: "Theme Follow the system, or pin light or dark." }, { key: "text-size", text: "Chat text size The conversation and the composer; menus keep their size." }] },
  { id: "network", label: "Network and sign-in", rows: [{ key: "host", text: "Listen on Every network this machine is on (0.0.0.0); other devices sign in." }, { key: "port", text: "Port" }, { key: "password", text: "Password Set. Type a new one to change it." }] },
  { id: "empty", label: "Zebra", rows: [] },
];
const edge: SettingsSectionText[] = [{ id: "x", label: "X", rows: [{ key: "report", text: "Report a problem" }, { key: "port", text: "Port" }, { key: "yml", text: "Read config.yml" }, { key: "regex", text: "a+b? c.d (e) [f] {g} \\h $i ^j k|l *m" }, { key: "unicode", text: "naïve café Über λ 東京" }] }];
const queries = ["", "   ", "port", "appearance", "COMPOSER", "network port", "port host", "password change", "zebra", "appearance theme", "device pair", "this device", "network and sign"];
const cases: Array<[string, unknown[]]> = [
  ...queries.map((query): [string, unknown[]] => ["matchSettings", [sections, query]]),
  ...["port", "yml", "rep", "eport", "config", "a+b?", "a+b", "c.d", "(e)", "[f]", "{g}", "\\h", "$i", "^j", "k|l", "*m", "NAÏVE", "café", "über", "λ", "東京", "unicode café"].map((query): [string, unknown[]] => ["matchSettings", [edge, query]]),
  ["matchSettings", [[], "x"]], ["matchSettings", [[{ id: "z", label: "Z", rows: [] }], ""]], ["matchSettings", [sections, "a b c d e"]],
];
export const golden: GoldenModule = { name: "settings-search", fns: { matchSettings } as unknown as Record<string, Fn>, cases };
