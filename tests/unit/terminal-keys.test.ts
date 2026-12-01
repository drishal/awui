import { readFileSync } from "node:fs";
import path from "node:path";
import { beforeAll, describe, expect, it } from "vitest";
import { decideKey, engineKey, type KeyDecision, type KeyEventLike } from "../../src/web/terminal/keys.js";
import { loadVt, type KeyInput, type Vt } from "../../src/web/terminal/vt.js";

/** A KeyboardEvent as the browser gives it for a US keyboard, with only what a test says. */
function ev(code: string, key: string, extra: Partial<KeyEventLike> = {}, state: string[] = []): KeyEventLike {
  return { type: "keydown", code, key, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, getModifierState: (k) => state.includes(k), ...extra };
}
const bytes = (d: KeyDecision) => (d.action === "send" ? new TextDecoder().decode(d.bytes) : null);

describe("decisions, with a stand-in encoder", () => {
  const seen: KeyInput[] = [];
  const encode = (input: KeyInput) => { seen.push(input); return new TextEncoder().encode(`<${input.key}|${input.mods}|${input.text ?? ""}>`); };
  const decide = (e: KeyEventLike, mac = false) => { seen.length = 0; return decideKey(e, encode, { mac }); };

  it("claims Tab so the browser does not move focus out of the frame", () => {
    const d = decide(ev("Tab", "Tab"));
    expect(d.action).toBe("send");
    expect(d.preventDefault).toBe(true);
  });
  it("falls back to a tab character when the encoder answers nothing for Tab, and to CSI Z for Shift+Tab", () => {
    const none = () => new Uint8Array();
    expect(bytes(decideKey(ev("Tab", "Tab"), none))).toBe("\t");
    expect(bytes(decideKey(ev("Tab", "Tab", { shiftKey: true }), none))).toBe("\x1b[Z");
  });
  it("copies on Ctrl+Shift+C and sends ^C for Ctrl+C", () => {
    expect(decide(ev("KeyC", "C", { ctrlKey: true, shiftKey: true }))).toEqual({ action: "copy", preventDefault: true });
    const d = decide(ev("KeyC", "c", { ctrlKey: true }));
    expect(d.action).toBe("send");
    expect(seen[0]).toMatchObject({ key: "C", mods: 2, text: "c" });
  });
  it("leaves paste to the browser: Ctrl+Shift+V and Shift+Insert are not swallowed, and plain Ctrl+V is ^V", () => {
    const plain = decide(ev("KeyV", "v", { ctrlKey: true }));
    expect(plain.action).toBe("send");
    expect(seen[0]).toMatchObject({ key: "V", mods: 2, text: "v" });
    expect(decide(ev("KeyV", "V", { ctrlKey: true, shiftKey: true }))).toEqual({ action: "native-paste", preventDefault: false });
    expect(decide(ev("Insert", "Insert", { shiftKey: true })).action).toBe("native-paste");
    expect(decide(ev("Insert", "Insert", { ctrlKey: true })).action).toBe("copy");
  });
  it("uses Cmd for copy and paste on a Mac, and leaves other Cmd chords to the browser", () => {
    expect(decide(ev("KeyC", "c", { metaKey: true }), true).action).toBe("copy");
    expect(decide(ev("KeyV", "v", { metaKey: true }), true).action).toBe("native-paste");
    expect(decide(ev("KeyT", "t", { metaKey: true }), true)).toEqual({ action: "pass", preventDefault: false });
    // Elsewhere Super/Win is the desktop's.
    expect(decide(ev("KeyC", "c", { metaKey: true })).action).toBe("pass");
  });
  it("describes Alt+key by the physical key, so a Mac's Option composition is not what is sent", () => {
    decide(ev("KeyB", "∫", { altKey: true }));
    expect(seen[0]).toMatchObject({ key: "B", mods: 4, text: "b", unshiftedCodepoint: 0x62 });
    decide(ev("KeyB", "B", { altKey: true, shiftKey: true }));
    expect(seen[0]).toMatchObject({ key: "B", mods: 5, text: "B" });
  });
  it("on a Mac, Option composes by default and is Alt only when asked", () => {
    const d = decideKey(ev("KeyB", "∫", { altKey: true }), (i) => { seen.push(i); return new TextEncoder().encode("ESC"); }, { mac: true });
    expect(bytes(d)).toBe("∫");
    seen.length = 0;
    const asAlt = decideKey(ev("KeyB", "∫", { altKey: true }), (i) => { seen.push(i); return new TextEncoder().encode("ESC"); }, { mac: true, optionAsAlt: true });
    expect(bytes(asAlt)).toBe("ESC");
    expect(seen[0]).toMatchObject({ key: "B", mods: 4, text: "b" });
  });
  it("on a Mac, a dead key under Option sends nothing yet", () => {
    const d = decideKey(ev("KeyE", "Dead", { altKey: true }), () => new TextEncoder().encode("X"), { mac: true });
    expect(d).toEqual({ action: "ignore", preventDefault: false });
  });
  it("types an AltGr character as text, and never gives the encoder the ctrl+alt Windows reports with it", () => {
    const d = decide(ev("KeyQ", "@", { ctrlKey: true, altKey: true }, ["AltGraph"]));
    expect(bytes(d)).toBe("@");
    expect(seen).toEqual([]);
  });
  it("ignores keys while an input method composes", () => {
    expect(decide(ev("KeyA", "a", { isComposing: true }))).toEqual({ action: "ignore", preventDefault: false });
    expect(decide(ev("KeyA", "Process", { keyCode: 229 })).action).toBe("ignore");
    expect(seen).toEqual([]);
  });
  it("sends nothing for a bare modifier, and keeps the developer tools reachable", () => {
    expect(decide(ev("ShiftLeft", "Shift", { shiftKey: true })).action).toBe("pass");
    expect(decide(ev("ControlLeft", "Control", { ctrlKey: true })).action).toBe("pass");
    expect(decide(ev("F12", "F12")).action).toBe("pass");
    expect(decide(ev("KeyI", "I", { ctrlKey: true, shiftKey: true })).action).toBe("pass");
  });
  it("marks a held key as a repeat, and reports a release", () => {
    decide(ev("KeyA", "a", { repeat: true }));
    expect(seen[0]?.action).toBe("repeat");
    decide(ev("KeyA", "a", { type: "keyup" }));
    expect(seen[0]?.action).toBe("release");
  });
  it("names the physical keys the engine knows", () => {
    expect(engineKey("KeyQ")).toBe("Q");
    expect(engineKey("Digit7")).toBe("DIGIT_7");
    expect(engineKey("ArrowUp")).toBe("ARROW_UP");
    expect(engineKey("F5")).toBe("F5");
    expect(engineKey("Numpad3")).toBe("NUMPAD_3");
    expect(engineKey("NoSuchKey")).toBe("UNIDENTIFIED");
  });
});

describe("against the real engine", () => {
  let vt: Vt;
  beforeAll(async () => { vt = await loadVt(readFileSync(path.join(import.meta.dirname, "..", "..", "src", "web", "terminal", "ghostty-vt-1.0.2-small.wasm"))); });
  const run = (e: KeyEventLike, write = "") => {
    const term = vt.createTerminal({ cols: 20, rows: 5 });
    if (write) term.write(write);
    try { return bytes(decideKey(e, (i) => term.encodeKey(i))); } finally { term.dispose(); }
  };

  it("sends what a shell expects for the ordinary keys", () => {
    expect(run(ev("KeyA", "a"))).toBe("a");
    expect(run(ev("KeyA", "A", { shiftKey: true }))).toBe("A");
    expect(run(ev("Digit1", "!", { shiftKey: true }))).toBe("!");
    expect(run(ev("Enter", "Enter"))).toBe("\r");
    expect(run(ev("Backspace", "Backspace"))).toBe("\x7f");
    expect(run(ev("Escape", "Escape"))).toBe("\x1b");
    expect(run(ev("Space", " "))).toBe(" ");
    expect(run(ev("Tab", "Tab"))).toBe("\t");
    expect(run(ev("Tab", "Tab", { shiftKey: true }))).toBe("\x1b[Z");
  });
  it("sends Alt+b as ESC b, even where Option composes another character", () => {
    expect(run(ev("KeyB", "b", { altKey: true }))).toBe("\x1bb");
    expect(run(ev("KeyB", "∫", { altKey: true }))).toBe("\x1bb");
    expect(run(ev("KeyB", "B", { altKey: true, shiftKey: true }))).toBe("\x1bB");
    expect(run(ev("Period", ".", { altKey: true }))).toBe("\x1b.");
  });
  it("sends the control characters Ctrl+letter makes, and always ^C for Ctrl+C", () => {
    expect(run(ev("KeyC", "c", { ctrlKey: true }))).toBe("\x03");
    expect(run(ev("KeyA", "a", { ctrlKey: true }))).toBe("\x01");
    expect(run(ev("KeyR", "r", { ctrlKey: true }))).toBe("\x12");
    expect(run(ev("KeyD", "d", { ctrlKey: true }))).toBe("\x04");
    expect(run(ev("KeyZ", "z", { ctrlKey: true }))).toBe("\x1a");
  });
  it("sends the navigation and function keys, following the program's cursor-key mode", () => {
    expect(run(ev("ArrowUp", "ArrowUp"))).toBe("\x1b[A");
    expect(run(ev("ArrowUp", "ArrowUp"), "\x1b[?1h")).toBe("\x1bOA");
    expect(run(ev("Home", "Home"))).toBe("\x1b[H");
    expect(run(ev("End", "End"))).toBe("\x1b[F");
    expect(run(ev("Delete", "Delete"))).toBe("\x1b[3~");
    expect(run(ev("PageUp", "PageUp"))).toBe("\x1b[5~");
    expect(run(ev("F5", "F5"))).toBe("\x1b[15~");
    expect(run(ev("ArrowLeft", "ArrowLeft", { ctrlKey: true }))).toBe("\x1b[1;5D");
  });
  it("switches to the kitty keyboard protocol when the program asks for it", () => {
    // CSI > 1 u pushes the "disambiguate escape codes" flag: Escape is then reported as CSI 27 u.
    expect(run(ev("Escape", "Escape"), "\x1b[>1u")).toBe("\x1b[27u");
  });
  it("sends Ctrl+V as ^V, so vim's visual block and readline's quoted insert work", () => {
    expect(run(ev("KeyV", "v", { ctrlKey: true }))).toBe("\x16");
  });
  it("sends a key with no code but some text as that text", () => {
    expect(run(ev("", "x"))).toBe("x");
    expect(run(ev("", "é"))).toBe("é");
  });
  it("keeps Alt on the letter the layout types, not on the US key under it", () => {
    // AZERTY: the "a" is on the physical KeyQ. Dvorak: the "b" is on KeyN, the "n" on KeyL.
    expect(run(ev("KeyQ", "a", { altKey: true }))).toBe("\x1ba");
    expect(run(ev("KeyN", "b", { altKey: true }))).toBe("\x1bb");
    expect(run(ev("KeyL", "n", { altKey: true }))).toBe("\x1bn");
    expect(run(ev("KeyQ", "A", { altKey: true, shiftKey: true }))).toBe("\x1bA");
    // A composing layout (Cyrillic, or a Mac's Option) falls back to the physical key.
    expect(run(ev("KeyA", "ф", { altKey: true }))).toBe("\x1ba");
  });
  it("types an AltGr character as itself", () => {
    expect(run(ev("KeyQ", "@", { ctrlKey: true, altKey: true }, ["AltGraph"]))).toBe("@");
    expect(run(ev("KeyE", "€", { ctrlKey: true, altKey: true }, ["AltGraph"]))).toBe("€");
  });
});
