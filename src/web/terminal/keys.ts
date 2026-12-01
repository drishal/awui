// What a keyboard event means to the terminal: bytes for the shell, a copy, a paste, or "not ours". Pure: the event is
// a plain object (a real KeyboardEvent fits it) and the engine's key encoder is passed in, so every rule here is
// testable without a browser (tests/unit/terminal-keys.test.ts also runs it against the real engine).
//
// The rules, and why they are the way they are:
//  - The engine does the encoding (arrows, F-keys, Ctrl+letters, application cursor mode, the kitty keyboard
//    protocol), so what a program turned on is honoured. This module only describes the event to it.
//  - Tab and everything the shell can use is claimed (preventDefault): in an iframe the browser's own Tab would move
//    focus out of the terminal.
//  - Copy is Ctrl+Shift+C (Cmd+C on a Mac). Ctrl+C is always ^C, as in any Linux terminal; there is no "copy when text
//    is selected" mode that would eat an interrupt.
//  - Paste is left to the browser: Ctrl+Shift+V and Shift+Insert (Cmd+V on a Mac) are not claimed, so the `paste`
//    event fires with the clipboard text (reading the clipboard directly would need a permission prompt, notably in
//    Electron). Plain Ctrl+V is ^V, which vim and readline use.
//  - Alt+key sends ESC then the key (the engine's Alt-as-meta), built from the physical key, so on a Mac with Option
//    as Alt, Option+b is ESC b and not "∫"; with Option as a composing key (the Mac default) it types "∫".
//    AltGr, the key that types { or @ on many layouts, is text, not Alt.
//  - While an input method is composing (isComposing, or keyCode 229) nothing is sent: the composition's own
//    events carry the finished text.

import { Mods, type KeyInput } from "./vt.js";

/** The parts of a KeyboardEvent this module reads. */
export interface KeyEventLike {
  type?: string;
  key: string;
  code: string;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  repeat?: boolean;
  isComposing?: boolean;
  keyCode?: number;
  getModifierState?: (key: string) => boolean;
}

export type KeyDecision =
  /** Send these bytes to the PTY and swallow the event. */
  | { action: "send"; bytes: Uint8Array; preventDefault: true }
  /** Copy the selection to the clipboard; the event is swallowed. */
  | { action: "copy"; preventDefault: true }
  /** Let the browser paste: the `paste` event follows, and sends the text. The event is NOT swallowed. */
  | { action: "native-paste"; preventDefault: false }
  /** An input method is composing: send nothing, leave the event alone. */
  | { action: "ignore"; preventDefault: false }
  /** Nothing to send and nothing to claim (a bare modifier, a browser shortcut): the browser keeps the event. */
  | { action: "pass"; preventDefault: false };

/** The engine's key encoder, as a function. An empty result means "this key sends nothing". */
export type KeyEncoder = (input: KeyInput) => Uint8Array;

export interface KeyOptions {
  /** A Mac: Cmd+C and Cmd+V copy and paste, and other Cmd chords belong to the browser. */
  mac?: boolean;
  /**
   * Option is Alt (ESC prefix) rather than a composing key. Default: on everywhere but a Mac. Where it is off, Option+b
   * types what the layout makes of it ("∫"), as any Mac text field does.
   */
  optionAsAlt?: boolean;
}

const send = (bytes: Uint8Array): KeyDecision => bytes.length > 0 ? { action: "send", bytes, preventDefault: true } : { action: "pass", preventDefault: false };

const utf8 = new TextEncoder();

/** KeyboardEvent.code -> the engine's key name (GhosttyKey), for the keys whose names are not a rule. */
const NAMED: Record<string, string> = {
  Backquote: "BACKQUOTE", Backslash: "BACKSLASH", BracketLeft: "BRACKET_LEFT", BracketRight: "BRACKET_RIGHT", Comma: "COMMA", Equal: "EQUAL",
  IntlBackslash: "INTL_BACKSLASH", IntlRo: "INTL_RO", IntlYen: "INTL_YEN", Minus: "MINUS", Period: "PERIOD", Quote: "QUOTE", Semicolon: "SEMICOLON", Slash: "SLASH",
  AltLeft: "ALT_LEFT", AltRight: "ALT_RIGHT", Backspace: "BACKSPACE", CapsLock: "CAPS_LOCK", ContextMenu: "CONTEXT_MENU", ControlLeft: "CONTROL_LEFT",
  ControlRight: "CONTROL_RIGHT", Enter: "ENTER", MetaLeft: "META_LEFT", MetaRight: "META_RIGHT", ShiftLeft: "SHIFT_LEFT", ShiftRight: "SHIFT_RIGHT", Space: "SPACE",
  Tab: "TAB", Delete: "DELETE", End: "END", Help: "HELP", Home: "HOME", Insert: "INSERT", PageDown: "PAGE_DOWN", PageUp: "PAGE_UP", ArrowDown: "ARROW_DOWN",
  ArrowLeft: "ARROW_LEFT", ArrowRight: "ARROW_RIGHT", ArrowUp: "ARROW_UP", NumLock: "NUM_LOCK", Escape: "ESCAPE", PrintScreen: "PRINT_SCREEN",
  ScrollLock: "SCROLL_LOCK", Pause: "PAUSE", NumpadAdd: "NUMPAD_ADD", NumpadComma: "NUMPAD_COMMA", NumpadDecimal: "NUMPAD_DECIMAL", NumpadDivide: "NUMPAD_DIVIDE",
  NumpadEnter: "NUMPAD_ENTER", NumpadEqual: "NUMPAD_EQUAL", NumpadMultiply: "NUMPAD_MULTIPLY", NumpadSubtract: "NUMPAD_SUBTRACT",
};

/** The engine's name for a physical key, or UNIDENTIFIED for one it has no name for (it then sends the text alone). */
export function engineKey(code: string): string {
  const named = NAMED[code];
  if (named) return named;
  let m = /^Key([A-Z])$/.exec(code);
  if (m) return m[1] as string;
  m = /^Digit([0-9])$/.exec(code);
  if (m) return `DIGIT_${m[1]}`;
  m = /^Numpad([0-9])$/.exec(code);
  if (m) return `NUMPAD_${m[1]}`;
  m = /^F([0-9]{1,2})$/.exec(code);
  if (m && Number(m[1]) >= 1 && Number(m[1]) <= 25) return `F${m[1]}`;
  return "UNIDENTIFIED";
}

/** The character a key types with no modifiers on a US layout: what the kitty protocol calls its unshifted code point. */
const UNSHIFTED: Record<string, string> = {
  Backquote: "`", Backslash: "\\", BracketLeft: "[", BracketRight: "]", Comma: ",", Equal: "=", Minus: "-", Period: ".", Quote: "'", Semicolon: ";", Slash: "/", Space: " ",
};
function unshifted(code: string): number | undefined {
  const letter = /^Key([A-Z])$/.exec(code);
  if (letter) return (letter[1] as string).toLowerCase().charCodeAt(0);
  const digit = /^Digit([0-9])$/.exec(code);
  if (digit) return (digit[1] as string).charCodeAt(0);
  const symbol = UNSHIFTED[code];
  return symbol === undefined ? undefined : symbol.charCodeAt(0);
}

/** The key as one printable character, or null (Enter, ArrowUp, Shift, Dead, ...). */
function printable(key: string): string | null {
  const points = [...key];
  if (points.length !== 1) return null;
  const cp = (points[0] as string).codePointAt(0) as number;
  return cp < 0x20 || cp === 0x7f || (cp >= 0x80 && cp < 0xa0) ? null : key;
}

const BARE_MODIFIERS = new Set(["Shift", "Control", "Alt", "Meta", "AltGraph", "CapsLock", "NumLock", "ScrollLock", "Fn", "FnLock", "OS", "Hyper", "Super", "Symbol", "SymbolLock"]);

/** Decides what a keyboard event means. */
export function decideKey(event: KeyEventLike, encode: KeyEncoder, options: KeyOptions = {}): KeyDecision {
  if (event.isComposing === true || event.keyCode === 229) return { action: "ignore", preventDefault: false };
  if (BARE_MODIFIERS.has(event.key)) return { action: "pass", preventDefault: false };
  const { ctrlKey: ctrl, shiftKey: shift, altKey: alt, metaKey: meta } = event;
  const lower = event.key.toLowerCase();
  const release = event.type === "keyup";

  if (!release) {
    // Copy and paste. A Mac uses Cmd; elsewhere Ctrl+Shift (and the old Ctrl/Shift+Insert pair).
    if (options.mac === true) {
      if (meta && !ctrl && !alt && lower === "c") return { action: "copy", preventDefault: true };
      if (meta && !ctrl && !alt && lower === "v") return { action: "native-paste", preventDefault: false };
    } else {
      if (ctrl && shift && !alt && !meta && event.code === "KeyC") return { action: "copy", preventDefault: true };
      if (ctrl && shift && !alt && !meta && event.code === "KeyV") return { action: "native-paste", preventDefault: false };
      // Plain Ctrl+V is not a paste: it is ^V (vim's visual block, readline's quoted insert), as in any Linux terminal.
      if (ctrl && !shift && !alt && !meta && event.code === "Insert") return { action: "copy", preventDefault: true };
      if (shift && !ctrl && !alt && !meta && event.code === "Insert") return { action: "native-paste", preventDefault: false };
    }
    // The browser's developer tools stay reachable.
    if (event.code === "F12" || (ctrl && shift && (event.code === "KeyI" || event.code === "KeyJ"))) return { action: "pass", preventDefault: false };
  }
  // Super / Cmd chords are the window manager's and the browser's, not the shell's.
  if (meta) return { action: "pass", preventDefault: false };

  // AltGr types a character (many layouts: { [ @ € ...); on Windows it also reports ctrl+alt, which must not reach the encoder.
  const altGraph = event.getModifierState?.("AltGraph") === true;
  const text = printable(event.key);
  if (altGraph && text !== null) return release ? { action: "pass", preventDefault: false } : send(utf8.encode(text));

  // A Mac's Option as a composing key: the layout's text is what is typed, with no Alt in it.
  const composes = alt && options.mac === true && !(options.optionAsAlt ?? false) && !ctrl;
  // A dead key (Option+e before an "é") starts a composition the layout finishes; it sends nothing on its own.
  if (composes && event.key === "Dead") return { action: "ignore", preventDefault: false };
  if (composes && text !== null && !release) return send(utf8.encode(text));
  let mods = 0;
  if (shift) mods |= Mods.shift;
  if (ctrl) mods |= Mods.ctrl;
  if (alt) mods |= Mods.alt;
  if (event.getModifierState?.("CapsLock") === true) mods |= Mods.capsLock;
  if (event.getModifierState?.("NumLock") === true) mods |= Mods.numLock;

  const input: KeyInput = { key: engineKey(event.code), mods, action: release ? "release" : event.repeat === true ? "repeat" : "press" };
  // The key's unshifted character is what the layout says when it says an ASCII one (AZERTY's "a" sits on the physical
  // KeyQ); only a key whose text is no help (a symbol typed with Shift, a non-ASCII letter) falls back to the US cap.
  const ascii = text !== null && (text.codePointAt(0) as number) < 0x80;
  let base = unshifted(event.code);
  if (ascii && /[A-Za-z]/.test(text)) base = text.toLowerCase().charCodeAt(0);
  else if (ascii && !shift) base = text.charCodeAt(0);
  if (base !== undefined) input.unshiftedCodepoint = base;
  if (text !== null) {
    // With Alt held, a non-ASCII text is a composition (a Mac's Option+b is "∫", a Cyrillic layout's key is "ф"): Alt
    // is a meta key here, so the program gets the physical key's own character, shifted if Shift is down. An ASCII
    // text is already what the layout means, whatever its physical key (AZERTY's "a" sits on the physical KeyQ and Alt+a is ESC a; Dvorak's "b" sits on KeyN and Alt+b is ESC b).
    let typed = text;
    if (alt && !ctrl && !ascii && base !== undefined) {
      const ch = String.fromCharCode(base);
      typed = shift ? (/[a-z]/.test(ch) ? ch.toUpperCase() : text) : ch;
    }
    input.text = typed;
    // Shift made a capital or a symbol out of the key: that is in the text already and is not sent again.
    if (shift && typed !== String.fromCharCode(base ?? 0)) input.consumedMods = Mods.shift;
  }
  const bytes = encode(input);
  if (release) return send(bytes);
  // A Tab the engine answers with nothing still has to stay out of the browser's focus order.
  if (bytes.length === 0 && event.code === "Tab" && !ctrl && !alt) return send(utf8.encode(shift ? "\x1b[Z" : "\t"));
  return send(bytes);
}
