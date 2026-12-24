import { SHORTCUTS, balanceColumns, filterShortcuts, isDictateKey, isModKey, isNewChatKey, isShortcutsKey, keyCaps, keyHint, onMac, shortcutHint, tabStep } from "../../../src/web/shortcuts.js";
import type { Fn, GoldenModule } from "./types.js";

const key = (k: string, mods: { ctrl?: boolean; meta?: boolean; alt?: boolean; shift?: boolean; code?: string } = {}, inBox = false) => ({
  key: k, code: mods.code ?? "", ctrlKey: mods.ctrl ?? false, metaKey: mods.meta ?? false, altKey: mods.alt ?? false, shiftKey: mods.shift ?? false,
  target: { included: inBox, inBox, closest: () => (inBox ? {} : null) } as unknown as EventTarget,
});
const keys = [
  key("?"), key("?", {}, true), key("/", { ctrl: true }, true), key("/", { meta: true }), key("/", { meta: true }), key("?", { ctrl: true }), key("/"),
  key("n", { ctrl: true, code: "KeyN" }), key("n", { meta: true, code: "KeyN" }), key("n", { meta: true, code: "KeyN" }), key("n", { ctrl: true, code: "KeyN" }, true),
  key("N", { ctrl: true, shift: true, code: "KeyN" }), key("n", { ctrl: true, alt: true, code: "KeyN" }),
  key("[", { ctrl: true, code: "BracketLeft" }), key("]", { ctrl: true, code: "BracketRight" }), key("[", { meta: true, code: "BracketLeft" }),
];
const combos = ["Mod+Shift+F", "Alt+Shift+T", "+", "Mod+K", "?", "Esc", "Mod+Alt+Enter", "Alt+Shift+←", "", "Mod+/"];

export const golden: GoldenModule = {
  name: "shortcuts",
  fns: {
    shortcuts: () => SHORTCUTS,
    onMac: onMac,
    isModKey: isModKey,
    keyCaps: keyCaps,
    keyHint: keyHint,
    shortcutHint: shortcutHint,
    filterShortcuts: filterShortcuts,
    balanceColumns: balanceColumns,
    isShortcutsKey: isShortcutsKey,
    isNewChatKey: isNewChatKey,
    tabStep: tabStep,
    isDictateKey: isDictateKey,
    onMacString: ((platform: string) => /Mac|iPhone|iPad/.test(platform)) as Fn,
  },
  cases: [
    ["shortcuts", []],
    ...["MacIntel", "iPhone", "iPad", "", "Linux", "Windows", "Mac"].map((platform): [string, unknown[]] => ["onMacString", [platform]]),
    ...[false, true].flatMap((ctrlKey): Array<[string, unknown[]]> => [false, true].flatMap((metaKey): Array<[string, unknown[]]> => [false, true].map((mac) => ["isModKey", [{ ctrlKey, metaKey }, mac]]))),
    ...combos.flatMap((combo): Array<[string, unknown[]]> => [false, true].flatMap((mac): Array<[string, unknown[]]> => [["keyCaps", [combo, mac]], ["keyHint", [combo, mac]]])),
    ...["palette", "search", "new", "nothing", "", "shortcuts", "header-reorder"].flatMap((id): Array<[string, unknown[]]> => [false, true].map((mac) => ["shortcutHint", [id, mac]])),
    ...["stash", "ctrl+shift+f", "ctrl shift f", "⌘⇧F", "⌘K", "zzz", "", "   ", "new tab", "Tab", "mod+n", "New Chat"].flatMap((query): Array<[string, unknown[]]> => [false, true].map((mac) => ["filterShortcuts", [query, mac]])),
    ["balanceColumns", [SHORTCUTS]],
    ["balanceColumns", [filterShortcuts("stash", false)]],
    ["balanceColumns", [[]]],
    ...keys.flatMap((event): Array<[string, unknown[]]> => [false, true].map((mac) => ["isShortcutsKey", [event, mac]])),
    ...keys.flatMap((event): Array<[string, unknown[]]> => [false, true].map((mac) => ["isNewChatKey", [event, mac]])),
    ...keys.flatMap((event): Array<[string, unknown[]]> => [false, true].map((mac) => ["tabStep", [event, mac]])),
    ...(["KeyD", "KeyN", "KeyF"] as const).flatMap((code) => [false, true].flatMap((ctrlKey) => [false, true].flatMap((metaKey) => [false, true].flatMap((altKey) => [false, true].flatMap((shiftKey) => [false, true].map((mac): [string, unknown[]] => ["isDictateKey", [{ key: code, code, ctrlKey, metaKey, altKey, shiftKey, target: { included: false, inBox: false, closest: () => null } }, mac]])))))),
  ],
};
