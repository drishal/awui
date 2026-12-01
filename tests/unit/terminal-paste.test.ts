import { describe, expect, it } from "vitest";
import { TERMINAL_WRITE_MAX, terminalWriteSchema } from "../../src/shared/protocol.js";
import { pastedText, pasteBytes, writePieces, type PasteEngine } from "../../src/web/terminal/paste.js";

const text = (b: Uint8Array | null) => (b === null ? null : new TextDecoder().decode(b));

describe("what a paste carries", () => {
  it("reads the plain text, and nothing when there is none", () => {
    expect(pastedText({ getData: (t) => (t === "text/plain" ? "hello" : "") })).toBe("hello");
    expect(pastedText({ getData: () => "" })).toBeNull();
    expect(pastedText(null)).toBeNull();
  });
});

describe("the bytes of a paste", () => {
  // The wrapper asks the engine; the encoding itself is tested against the real engine in ghostty-vt.test.ts.
  const engine = (bracketed: boolean): PasteEngine => ({
    bracketedPaste: bracketed,
    encodePaste: (t, b) => new TextEncoder().encode(b ? `<${t}>` : t),
  });
  it("asks for brackets exactly when the program turned them on", () => {
    expect(text(pasteBytes("x", engine(true)))).toBe("<x>");
    expect(text(pasteBytes("x", engine(false)))).toBe("x");
  });
  it("sends nothing for an empty paste", () => {
    expect(pasteBytes("", engine(true))).toBeNull();
    expect(pasteBytes(null, engine(true))).toBeNull();
  });
});

describe("pieces for the write route", () => {
  it("leaves a short paste whole and cuts a long one in order, without losing a character", () => {
    expect(writePieces(new TextEncoder().encode("abc"))).toEqual(["abc"]);
    const long = "line\n".repeat(30_000);
    const pieces = writePieces(new TextEncoder().encode(long));
    expect(pieces.length).toBeGreaterThan(1);
    // Every piece is one the write route accepts, whatever the limit is.
    expect(pieces.every((p) => p.length <= TERMINAL_WRITE_MAX && terminalWriteSchema.safeParse({ data: p }).success)).toBe(true);
    expect(terminalWriteSchema.safeParse({ data: "x".repeat(TERMINAL_WRITE_MAX + 1) }).success).toBe(false);
    expect(pieces.join("")).toBe(long);
  });
  it("does not cut an emoji in half", () => {
    const s = "a😀".repeat(10);
    const pieces = writePieces(new TextEncoder().encode(s), 4);
    expect(pieces.join("")).toBe(s);
    for (const p of pieces) expect(p).not.toMatch(/[\ud800-\udbff]$/);
  });
  it("is empty for no bytes", () => {
    expect(writePieces(new Uint8Array())).toEqual([]);
  });
});
