import { describe, expect, it } from "vitest";
import { linkedUrl } from "../../src/web/link-text.js";

describe("pasted plain URLs", () => {
  it("turns a real pasted http(s) URL into an external anchor without touching its display text", () => {
    expect(linkedUrl("https://huggingface.co/ISTA-DASLab/Inkling-2-Mini-GSQ-RCO-GGUF/tree/main")).toEqual({ href: "https://huggingface.co/ISTA-DASLab/Inkling-2-Mini-GSQ-RCO-GGUF/tree/main", tail: "" });
  });
  it("keeps punctuation and closing sentence delimiters outside the destination", () => {
    expect(linkedUrl("https://example.com/docs?q=ing")).toEqual({ href: "https://example.com/docs?q=ing", tail: "" });
    expect(linkedUrl("https://example.com).")).toEqual({ href: "https://example.com/", tail: ")." });
    expect(linkedUrl("https://example.com/foo(bar).")).toEqual({ href: "https://example.com/foo(bar)", tail: "." });
    expect(linkedUrl("https://example.com/foo(bar)).")).toEqual({ href: "https://example.com/foo(bar)", tail: ")." });
  });
  it("rejects unknown or dangerous links", () => {
    expect(linkedUrl("javascript:alert(1)")).toBeNull();
    expect(linkedUrl("file:///etc/passwd")).toBeNull();
    expect(linkedUrl("https://")).toBeNull();
  });
});
