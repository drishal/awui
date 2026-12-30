// The side pane's tabs: which side chats are open, in the order they were opened, and which
// neighbour a closed one leaves shown.
import { describe, expect, it } from "vitest";
import type { SideChatSummary } from "../../src/shared/protocol.js";
import { closeSideTab, openSideTab, sideTabsOf } from "../../src/web/side-tabs.js";

const side = (id: string): SideChatSummary =>
  ({ id, chatId: `c-${id}`, sessionId: `fake:${id}`, title: id, status: "done", anchorTurn: null, throughTurn: 0, contextMode: "fork", readOnly: true, toolActivity: false, createdAt: 0, updatedAt: 0 }) as unknown as SideChatSummary;

describe("side tabs", () => {
  it("opens a side chat at the end, and an open one stays where it is", () => {
    expect(openSideTab([], "a")).toEqual(["a"]);
    expect(openSideTab(["a"], "b")).toEqual(["a", "b"]);
    // Opening the first again neither moves it to the end nor adds a second tab.
    expect(openSideTab(["a", "b", "c"], "a")).toEqual(["a", "b", "c"]);
    expect(openSideTab(["a", "b", "c"], "b")).toEqual(["a", "b", "c"]);
  });

  it("closes a tab and shows the next one, else the previous, and never re-sorts the rest", () => {
    // The middle one: the tab after it is shown.
    expect(closeSideTab(["a", "b", "c"], "b")).toEqual({ ids: ["a", "c"], show: "c" });
    // The last one: the tab before it is shown.
    expect(closeSideTab(["a", "b", "c"], "c")).toEqual({ ids: ["a", "b"], show: "b" });
    // The first one: the tab after it, never a wrap to the end.
    expect(closeSideTab(["a", "b", "c"], "a")).toEqual({ ids: ["b", "c"], show: "b" });
    // The only one: the pane has nothing left to show.
    expect(closeSideTab(["a"], "a")).toEqual({ ids: [], show: null });
  });

  it("closing a tab that is not open changes nothing and names no neighbour", () => {
    expect(closeSideTab(["a", "b"], "z")).toEqual({ ids: ["a", "b"], show: null });
    expect(closeSideTab([], "a")).toEqual({ ids: [], show: null });
  });

  it("never mutates the list it was given", () => {
    const ids = ["a", "b"];
    openSideTab(ids, "c");
    closeSideTab(ids, "a");
    expect(ids).toEqual(["a", "b"]);
  });

  it("lists the strip's tabs in their opened order, with the pane's own summary standing in until the parent lists it", () => {
    const a = side("a");
    const b = side("b");
    // Newest first in the parent's list, opened order in the strip.
    expect(sideTabsOf([b, a], null, ["a", "b"]).map((side) => side.id)).toEqual(["a", "b"]);
    // The one on show, not in the parent's list yet, is drawn from the pane's own copy.
    expect(sideTabsOf([a], b, ["a", "b"]).map((side) => side.id)).toEqual(["a", "b"]);
    // An id with no summary anywhere (a closed one that lingers a frame) draws nothing.
    expect(sideTabsOf([a], null, ["a", "z"]).map((side) => side.id)).toEqual(["a"]);
  });
});
