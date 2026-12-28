// Where the open chats are listed, and what a row of that list says.
import { describe, expect, it } from "vitest";
import { hasOthers, openChatRows, openChatsPlace, stripShown } from "../../src/web/open-chats.js";
import type { Tab, TabState } from "../../src/web/tabs.js";

const tab = (key: string, over: Partial<Tab> = {}): Tab => ({ key, harnessId: "claude", workspacePath: "/home/me/alpha", sessionId: key, chatId: key, title: key, unread: false, ...over });
const state = (tabs: Tab[], active: number): TabState => ({ tabs, active });

describe("where the open chats are listed", () => {
  it("reads anything unknown as automatic", () => {
    expect([undefined, "auto", "never", 1].map(openChatsPlace)).toEqual(["auto", "auto", "auto", "auto"]);
    expect(openChatsPlace("always")).toBe("always");
    expect(openChatsPlace("sidebar")).toBe("sidebar");
  });

  it("counts a chat other than the one on screen", () => {
    expect(hasOthers(state([], -1))).toBe(false);
    expect(hasOthers(state([tab("a")], 0))).toBe(false);
    // The start screen over one open chat: that chat is one to go back to.
    expect(hasOthers(state([tab("a")], -1))).toBe(true);
    expect(hasOthers(state([tab("a"), tab("b")], 0))).toBe(true);
  });

  it("draws the strip by the choice, and never a strip of one in a narrow window", () => {
    const one = state([tab("a")], 0);
    const two = state([tab("a"), tab("b")], 0);
    expect(stripShown("auto", one, false)).toBe(false);
    expect(stripShown("auto", two, true)).toBe(true);
    expect(stripShown("always", one, false)).toBe(true);
    expect(stripShown("always", one, true)).toBe(false);
    expect(stripShown("always", state([], -1), false)).toBe(false);
    expect(stripShown("sidebar", two, false)).toBe(false);
  });
});

describe("a row of the list", () => {
  const about = { statusOf: (t: Tab) => (t.key === "run" ? ("running" as const) : ("idle" as const)), askingOf: (t: Tab) => t.key === "ask", harnessName: () => "Claude Code", inProject: (id: string) => id !== "awui" };
  const rows = openChatRows(
    state([tab("run"), tab("ask"), tab("done", { unread: true }), tab("words", { sessionId: null, chatId: null }), tab("room", { roomId: "r" }), tab("page", { harnessId: "awui" }), tab("")], 2),
    about,
  );
  it("says its state once, in full to a screen reader", () => {
    expect(rows.map((r) => r.label)).toEqual(["run · Working", "ask · Needs you", "done · Finished while away", "words · Draft", "room", "page", "New chat"]);
    expect(rows.map((r) => r.word)).toEqual([null, "Needs you", "Finished", "Draft", null, null, null]);
    expect(rows.map((r) => r.mark)).toEqual(["working", "asking", "idle", "idle", "room", "idle", "idle"]);
  });
  it("says where it runs, and which one is shown", () => {
    expect(rows[0]!.detail).toBe("alpha · Claude Code");
    expect(rows[4]!.detail).toBe("Room");
    expect(rows[5]!.detail).toBe("Claude Code");
    expect(rows.map((r) => r.current)).toEqual([false, false, true, false, false, false, false]);
  });
});
