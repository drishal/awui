// Unsent new chats: their words by tab, in storage while the tab is open, in memory while it can still be reopened.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PendingImage } from "../../src/web/images.js";
import { StartDrafts, draftTitle, hasDraft } from "../../src/web/start-drafts.js";
import { NO_TABS, addDraft, draftTab, isDraft, placeTab } from "../../src/web/tabs.js";

const image = { mimeType: "image/png", data: "aa" } as PendingImage;

let stored: Map<string, string>;
beforeEach(() => {
  stored = new Map();
  vi.stubGlobal("window", {
    localStorage: {
      getItem: (k: string) => stored.get(k) ?? null,
      setItem: (k: string, v: string) => void stored.set(k, v),
      removeItem: (k: string) => void stored.delete(k),
    },
  });
});
afterEach(() => vi.unstubAllGlobals());

describe("a draft's name", () => {
  it("is its first line with words, on one line and cut", () => {
    expect(draftTitle({ text: "\n  fix   the\ttabs \nand more", images: [] })).toBe("fix the tabs");
    expect(Array.from(draftTitle({ text: "é".repeat(200), images: [] }))).toHaveLength(60);
  });
  it("is New chat without words", () => {
    expect(draftTitle(null)).toBe("New chat");
    expect(draftTitle({ text: " \n ", images: [image] })).toBe("New chat");
  });
});

it("spaces alone are nothing to keep, a picture alone is", () => {
  expect(hasDraft({ text: " \n", images: [] })).toBe(false);
  expect(hasDraft({ text: "", images: [image] })).toBe(true);
  expect(hasDraft(null)).toBe(false);
});

describe("StartDrafts", () => {
  it("brings the words back after a reload, and the pictures while the page lives", () => {
    const before = new StartDrafts();
    before.set("t1", { text: "words", images: [image] });
    expect(before.get("t1")).toEqual({ text: "words", images: [image] });
    expect(new StartDrafts().get("t1")).toEqual({ text: "words", images: [] });
  });
  it("forgets an emptied draft", () => {
    const drafts = new StartDrafts();
    drafts.set("t1", { text: "words", images: [] });
    drafts.set("t1", { text: "", images: [] });
    expect(drafts.get("t1")).toBeNull();
    expect(stored.size).toBe(0);
  });
  it("parks a closed tab's words in memory only", () => {
    new StartDrafts().set("t1", { text: "words", images: [] });
    const drafts = new StartDrafts();
    drafts.park("t1");
    expect(stored.size).toBe(0);
    expect(drafts.get("t1")?.text).toBe("words");
    drafts.drop("t1");
    expect(drafts.get("t1")).toBeNull();
  });
});

it("a draft added at the end leaves the shown tab shown", () => {
  const one = placeTab(NO_TABS, { ...draftTab("fake", "/p"), chatId: "c1", title: "one" });
  const two = addDraft(one, { ...draftTab("fake", "/p"), title: "later" });
  expect(two.active).toBe(0);
  expect(two.tabs.map((t) => t.title)).toEqual(["one", "later"]);
  expect(two.tabs.map(isDraft)).toEqual([false, true]);
  expect(addDraft({ ...one, active: -1 }, draftTab("fake", "/p")).active).toBe(-1);
});
