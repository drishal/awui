// The session list's settle refresh: a chat's own settle key triggers one refresh, and switching
// between tabs whose chat values are unchanged triggers none.
import { describe, expect, it } from "vitest";
import { settleChanged, settleKeyOf } from "../../src/web/sessions.js";

describe("the session list's settle refresh", () => {
  it("changes only when status, title or sessionId of that chat changes", () => {
    const chat = { chatId: "c1", status: "idle", title: "One", sessionId: "fake:s1" };
    expect(settleKeyOf({ ...chat, status: "running" })).toBe(settleKeyOf({ ...chat, status: "compacting" }));
    expect(settleKeyOf({ ...chat, status: "running" })).not.toBe(settleKeyOf(chat));
    expect(settleKeyOf({ ...chat, title: "Two" })).not.toBe(settleKeyOf(chat));
    expect(settleKeyOf(null)).toBe("");
  });

  it("skips a tab switch back to a chat whose key it already refreshed", () => {
    const seen = new Map<string, string>();
    const a = settleKeyOf({ chatId: "a", status: "idle", title: "A", sessionId: "fake:a" });
    const b = settleKeyOf({ chatId: "b", status: "idle", title: "B", sessionId: "fake:b" });
    expect(settleChanged(seen, "a", a)).toBe(true);
    expect(settleChanged(seen, "b", b)).toBe(true);
    expect(settleChanged(seen, "a", a)).toBe(false);
    expect(settleChanged(seen, "b", b)).toBe(false);
  });

  it("refreshes again when the chat's run settles or its title arrives", () => {
    const seen = new Map<string, string>();
    const busy = settleKeyOf({ chatId: "a", status: "running", title: "New chat", sessionId: null });
    const idle = settleKeyOf({ chatId: "a", status: "idle", title: "Titled", sessionId: "fake:a" });
    expect(settleChanged(seen, "a", busy)).toBe(true);
    expect(settleChanged(seen, "a", idle)).toBe(true);
    expect(settleChanged(seen, "a", idle)).toBe(false);
  });
});
