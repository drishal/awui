// The vendored libghostty-vt module, driven through src/web/terminal/vt.ts exactly as the browser will drive it: the real
// wasm bytes, no mocks. These are the facts the terminal renderer stands on: what a write puts on the screen, which rows are
// dirty, the colours, the terminal's own answers to the shell's queries, the key and paste encodings, and the text formatter.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import path from "node:path";
import { beforeAll, describe, expect, it } from "vitest";
import { loadVt, Mods, type RowCells, type Terminal, type Vt } from "../../src/web/terminal/vt.js";

const WASM = path.join(import.meta.dirname, "..", "..", "src", "web", "terminal", "ghostty-vt-1.0.2-small.wasm");
const bytes = readFileSync(WASM);
let vt: Vt;
beforeAll(async () => { vt = await loadVt(bytes); });

/** A terminal that collects the replies it makes. */
function make(cols = 20, rows = 5): { term: Terminal; replies: string[] } {
  const replies: string[] = [];
  const term = vt.createTerminal({ cols, rows, onReply: (b) => replies.push(new TextDecoder().decode(b)) });
  return { term, replies };
}
const rowText = (cells: RowCells) => { let s = ""; for (let x = 0; x < cells.cols; x++) s += cells.codepoint[x] ? (cells.graphemes.get(x) ?? String.fromCodePoint(cells.codepoint[x] as number)) : " "; return s.trimEnd(); };
const dirtyRows = (term: Terminal): Map<number, string> => { const out = new Map<number, string>(); term.forEachRow((y, c) => out.set(y, rowText(c))); return out; };
const str = (b: Uint8Array) => new TextDecoder().decode(b);

describe("the vendored module", () => {
  it("is the build scripts/fetch-ghostty-vt.mjs verifies, and loads with no imports", () => {
    expect(createHash("sha256").update(bytes).digest("hex")).toBe("db63f0ed3525b5b562bdc80158bdca2bbdc1e978f8db5baf28d0db56b3fbdc2a");
    expect(WebAssembly.Module.imports(new WebAssembly.Module(bytes))).toEqual([]);
    expect(vt.version).toBe("1.0.2");
  });
});

describe("screen, dirty rows and colours", () => {
  it("writing 'hi', a newline and red text shows in the formatter, the dirty rows, and the cell colour", () => {
    const { term } = make();
    term.write("hi\r\n\x1b[31mred");
    expect(term.text()).toBe("hi\nred");
    expect(term.update()).toBe("full");
    const palette = term.colors().palette;
    const seen = new Map<number, { text: string; fg: number[] }>();
    term.forEachRow((y, c) => seen.set(y, { text: rowText(c), fg: Array.from(c.fg.subarray(0, 3)) }));
    expect(seen.get(0)?.text).toBe("hi");
    expect(seen.get(0)?.fg).toEqual([-1, -1, -1]); // the default colour is not a colour
    expect(seen.get(1)?.text).toBe("red");
    expect(seen.get(1)?.fg).toEqual([palette[1], palette[1], palette[1]]); // SGR 31 is palette entry 1
    expect(palette[1]).not.toBe(term.colors().foreground);
    term.dispose();
  });

  it("reports only what changed after clean()", () => {
    const { term } = make();
    term.write("one\r\ntwo");
    term.update();
    term.clean();
    expect(term.update()).toBe("clean");
    expect(dirtyRows(term).size).toBe(0);
    term.write("\x1b[1;1HX");
    expect(term.update()).toBe("partial");
    // The row written to, and the row the cursor left, are redrawn; nothing else.
    const rows = dirtyRows(term);
    expect(rows.get(0)).toBe("Xne");
    expect(rows.size).toBeLessThanOrEqual(2);
    term.dispose();
  });

  it("carries bold, wide characters and combining marks", () => {
    const { term } = make();
    term.write("\x1b[1mB\x1b[0m漢é");
    term.update();
    const flags = vt.cellFlags;
    let checked = 0;
    term.forEachRow((y, c) => {
      if (y !== 0) return;
      checked++;
      expect((c.flags[0] as number) & flags.bold).toBeTruthy();
      expect(c.codepoint[1]).toBe(0x6f22);
      expect(c.wide[1]).toBe(1); // the left half of a wide character
      expect(c.wide[2]).toBe(2); // its blank right half
      expect(c.graphemes.get(3)).toBe("é");
    });
    expect(checked).toBe(1);
    term.dispose();
  });

  it("tracks the cursor, and resizes", () => {
    const { term } = make(10, 4);
    term.write("ab");
    term.update();
    expect(term.cursor()).toMatchObject({ x: 2, y: 0, visible: true, inViewport: true });
    term.resize(40, 6);
    expect([term.cols, term.rows]).toEqual([40, 6]);
    term.write("\r\nwide enough for forty columns!");
    term.update();
    expect(dirtyRows(term).get(1)).toBe("wide enough for forty columns!");
    expect(() => term.resize(0, 5)).toThrow(RangeError);
    term.dispose();
  });

  it("keeps scrollback, and shows the viewport's own text apart from the history", () => {
    const { term } = make(10, 3);
    for (let i = 1; i <= 12; i++) term.write(`line${i}\r\n`);
    term.update();
    expect(term.text("viewport")).not.toMatch(/line1\b/);
    expect(term.text("viewport")).toMatch(/line12/);
    expect(term.text()).toMatch(/line1\n/);
    const bar = term.scrollbar();
    expect(bar.total).toBeGreaterThan(bar.len);
    term.scroll("top");
    term.update();
    expect(term.text("viewport")).toMatch(/line1\b/);
    expect(term.cursor().inViewport).toBe(false);
    term.scroll("bottom");
    term.dispose();
  });
});

describe("the terminal answers the shell", () => {
  it("replies to a primary device attributes query (DA1) and a cursor position report (DSR)", () => {
    const { term, replies } = make();
    term.write("hi\r\nred");
    term.write("\x1b[c");
    expect(replies.at(-1)).toMatch(/^\x1b\[\?\d+(;\d+)*c$/);
    term.write("\x1b[6n");
    expect(replies.at(-1)).toBe("\x1b[2;4R"); // row 2, column 4 (one-based), after "red"
    term.write("\x1b[5n");
    expect(replies.at(-1)).toBe("\x1b[0n");
    term.dispose();
  });

  it("delivers a reply after the write that caused it, so a handler may write back", () => {
    const seen: string[] = [];
    const term: Terminal = vt.createTerminal({ cols: 10, rows: 3, onReply: () => { term.write("ok"); seen.push(term.text()); } });
    term.write("\x1b[c");
    expect(seen).toEqual(["ok"]);
    term.dispose();
  });
});

describe("replies that no write causes", () => {
  it("answers a resize with the in-band size report a program asked for (mode 2048), without waiting for the next write", () => {
    const { term, replies } = make(20, 5);
    term.write("\x1b[?2048h");
    replies.length = 0;
    term.resize(30, 6);
    // CSI 48 ; rows ; cols ; height px ; width px t
    expect(replies.at(-1)).toMatch(/^\x1b\[48;6;30;\d+;\d+t$/);
    term.dispose();
  });
});

describe("keys and paste", () => {
  it("encodes Alt+b as ESC b and Enter as a carriage return", () => {
    const { term } = make();
    expect(str(term.encodeKey({ key: "B", mods: Mods.alt, text: "b", unshiftedCodepoint: 0x62 }))).toBe("\x1bb");
    expect(str(term.encodeKey({ key: "ENTER", text: "\r" }))).toBe("\r");
    expect(str(term.encodeKey({ key: "C", mods: Mods.ctrl, text: "c", unshiftedCodepoint: 0x63 }))).toBe("\x03");
    expect(str(term.encodeKey({ key: "A", text: "a", unshiftedCodepoint: 0x61 }))).toBe("a");
    expect(str(term.encodeKey({ key: "TAB", text: "\t" }))).toBe("\t");
    expect(term.encodeKey({ key: "SHIFT_LEFT", mods: Mods.shift }).length).toBe(0); // a bare modifier sends nothing
    term.dispose();
  });

  it("takes the Option key's meaning as an option, and sends ESC b for Alt+b either way", () => {
    for (const optionAsAlt of [true, false]) {
      const term = vt.createTerminal({ cols: 10, rows: 3, optionAsAlt });
      expect(str(term.encodeKey({ key: "B", mods: Mods.alt, text: "b", unshiftedCodepoint: 0x62 }))).toBe("\x1bb");
      term.dispose();
    }
  });

  it("follows the program's cursor-key mode", () => {
    const { term } = make();
    expect(str(term.encodeKey({ key: "ARROW_UP" }))).toBe("\x1b[A");
    term.write("\x1b[?1h");
    expect(term.applicationCursorKeys).toBe(true);
    expect(str(term.encodeKey({ key: "ARROW_UP" }))).toBe("\x1bOA");
    term.dispose();
  });

  it("refuses a key name the engine does not have, instead of sending nothing", () => {
    const { term } = make();
    expect(() => term.encodeKey({ key: "NOT_A_KEY" })).toThrow(/NOT_A_KEY/);
    term.dispose();
  });

  it("reflects bracketed paste mode and wraps a paste only when it is on", () => {
    const { term } = make();
    expect(term.bracketedPaste).toBe(false);
    expect(str(term.encodePaste("a\nb"))).toBe("a\rb");
    term.write("\x1b[?2004h");
    expect(term.bracketedPaste).toBe(true);
    expect(str(term.encodePaste("a\nb"))).toBe("\x1b[200~a\nb\x1b[201~"); // inside brackets the program sees the text as it was
    // A paste cannot end the bracket early: the end marker inside the text is dropped.
    expect(str(term.encodePaste("x\x1b[201~rm -rf"))).not.toContain("\x1b[201~rm");
    term.write("\x1b[?2004l");
    expect(term.bracketedPaste).toBe(false);
    term.dispose();
  });
});

describe("lifetime", () => {
  it("refuses use after dispose", () => {
    const { term } = make();
    term.dispose();
    expect(() => term.write("x")).toThrow(/dispose/);
    term.dispose(); // twice is harmless
  });

  it("loads from a fetch response, with or without the wasm type", async () => {
    const typed = await loadVt(new Response(bytes, { headers: { "content-type": "application/wasm" } }));
    const plain = await loadVt(new Response(bytes, { headers: { "content-type": "application/octet-stream" } }));
    for (const engine of [typed, plain]) {
      const term = engine.createTerminal({ cols: 5, rows: 2 });
      term.write("ok");
      expect(term.text()).toBe("ok");
      term.dispose();
    }
  });
});
