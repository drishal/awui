import { describe, expect, it } from "vitest";
import { balanceColumns, filterShortcuts, isModKey, isNewChatKey, isShortcutsKey, keyCaps, keyHint, SHORTCUTS, shortcutHint, tabStep } from "../../src/web/shortcuts.js";
import { isPaletteKey } from "../../src/web/palette.js";

const key = (k: string, mods: { ctrl?: boolean; meta?: boolean; alt?: boolean; shift?: boolean; code?: string } = {}, inBox = false) => ({
  key: k,
  code: mods.code ?? "",
  ctrlKey: mods.ctrl ?? false,
  metaKey: mods.meta ?? false,
  altKey: mods.alt ?? false,
  shiftKey: mods.shift ?? false,
  target: { closest: () => (inBox ? {} : null) } as unknown as EventTarget,
});

describe("keyboard shortcuts", () => {
  it("writes keys for the platform: Ctrl and Alt, or ⌘ and ⌥", () => {
    expect(keyCaps("Mod+Shift+F", false)).toEqual(["Ctrl", "Shift", "F"]);
    expect(keyCaps("Mod+Shift+F", true)).toEqual(["⌘", "⇧", "F"]);
    expect(keyHint("Alt+Shift+T", false)).toBe("Alt+Shift+T");
    expect(keyHint("Alt+Shift+T", true)).toBe("⌥⇧T");
    expect(keyCaps("+", false)).toEqual(["+"]);
    expect(keyCaps("Mod++", false)).toEqual(["Ctrl", "+"]);
  });

  it("gives the palette its hints from the same table", () => {
    expect(shortcutHint("search", false)).toBe("Ctrl+Shift+F");
    expect(shortcutHint("palette", true)).toBe("⌘K");
    expect(shortcutHint("nothing", false)).toBe("");
    const ids = SHORTCUTS.flatMap((g) => g.items.map((s) => s.id));
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("narrows to the shortcuts whose words or keys match", () => {
    const stash = filterShortcuts("stash", false);
    expect(stash).toHaveLength(1);
    expect(stash[0]?.items.map((s) => s.id)).toEqual(["stash"]);
    expect(filterShortcuts("ctrl+shift+f", false).flatMap((g) => g.items.map((s) => s.id))).toContain("search");
    expect(filterShortcuts("zzz", false)).toEqual([]);
    expect(filterShortcuts("", false)).toBe(SHORTCUTS);
  });

  it("splits the groups into two stacks of about the same height, in order", () => {
    const [left, right] = balanceColumns(SHORTCUTS);
    expect([...left, ...right]).toEqual(SHORTCUTS);
    const rows = (gs: typeof SHORTCUTS) => gs.reduce((n, g) => n + g.items.length + 2, 0);
    expect(Math.abs(rows(left) - rows(right))).toBeLessThanOrEqual(Math.max(...SHORTCUTS.map((g) => g.items.length + 2)));
    const one = filterShortcuts("stash", false);
    expect(balanceColumns(one)).toEqual([one, []]);
  });

  it("opens on ? outside a text box, and on Mod+/ anywhere", () => {
    expect(isShortcutsKey(key("?"))).toBe(true);
    expect(isShortcutsKey(key("?", {}, true))).toBe(false);
    expect(isShortcutsKey(key("/", { ctrl: true }, true))).toBe(true);
    expect(isShortcutsKey(key("/", { meta: true }), false)).toBe(false);
    expect(isShortcutsKey(key("/", { meta: true }), true)).toBe(true);
    expect(isShortcutsKey(key("?", { ctrl: true }))).toBe(false);
    expect(isShortcutsKey(key("/"))).toBe(false);
  });
});

// On Hyprland, Super+N switches workspace and the press still reaches the page: read as
// Mod it also started a new chat and put the focus in its composer (Linux, 2026).
describe("Mod is Ctrl off a Mac, never Super", () => {
  it("takes Ctrl and ignores Meta on Linux and Windows", () => {
    expect(isModKey({ ctrlKey: true, metaKey: false }, false)).toBe(true);
    expect(isModKey({ ctrlKey: false, metaKey: true }, false)).toBe(false);
    expect(isModKey({ ctrlKey: true, metaKey: true }, false)).toBe(true);
  });

  it("keeps ⌘ Mod on a Mac, and Ctrl beside it", () => {
    expect(isModKey({ ctrlKey: false, metaKey: true }, true)).toBe(true);
    expect(isModKey({ ctrlKey: true, metaKey: false }, true)).toBe(true);
    expect(isModKey({ ctrlKey: false, metaKey: false }, true)).toBe(false);
  });

  it("starts a chat on Ctrl+N, and never on Super+N", () => {
    expect(isNewChatKey(key("n", { ctrl: true, code: "KeyN" }), false)).toBe(true);
    expect(isNewChatKey(key("n", { meta: true, code: "KeyN" }), false)).toBe(false);
    expect(isNewChatKey(key("n", { meta: true, code: "KeyN" }), true)).toBe(true);
    // A letter typed in the box is a letter, on either platform.
    expect(isNewChatKey(key("n", { ctrl: true, code: "KeyN" }, true), false)).toBe(false);
    expect(isNewChatKey(key("N", { ctrl: true, shift: true, code: "KeyN" }), false)).toBe(false);
    expect(isNewChatKey(key("n", { ctrl: true, alt: true, code: "KeyN" }), false)).toBe(false);
  });

  it("steps tabs on Ctrl+[ and Ctrl+], not on Super", () => {
    expect(tabStep(key("[", { ctrl: true, code: "BracketLeft" }), false)).toBe(-1);
    expect(tabStep(key("]", { ctrl: true, code: "BracketRight" }), false)).toBe(1);
    expect(tabStep(key("[", { meta: true, code: "BracketLeft" }), false)).toBe(0);
    expect(tabStep(key("[", { ctrl: true, code: "BracketLeft" }), true)).toBe(-1);
    expect(tabStep(key("KeyN", { ctrl: true, code: "KeyN" }), false)).toBe(0);
  });

  it("opens the palette on Ctrl+K, and not on Super+K", () => {
    expect(isPaletteKey(key("k", { ctrl: true }), false)).toBe(true);
    expect(isPaletteKey(key("k", { meta: true }), false)).toBe(false);
    expect(isPaletteKey(key("k", { meta: true }), true)).toBe(true);
    expect(isPaletteKey(key("k", { ctrl: true, shift: true }), false)).toBe(false);
  });
});
