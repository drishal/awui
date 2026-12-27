import type { ChatSnapshot } from "../../../src/shared/protocol.js";
import { vi } from "vitest";
import type * as Tabs from "../../../src/web/tabs.js";
import { setPinned } from "../../../src/web/tab-order.js";
import type { Fn, GoldenModule } from "./types.js";
// Allocation is a supplied input on native surfaces; use one clock for this differential module.
Date.now = () => 0;
// Test files share a worker's modules (vitest.config.ts), and tabs.ts counts the keys it hands out: after tabs.test.ts
// has run in the same worker the first key here would not be "t00". A copy of its own starts the count again.
vi.resetModules();
const tabs = await import("../../../src/web/tabs.js");

const snap = (chatId: string, sessionId: string | null = `fake:${chatId}`, title = chatId) => ({ chatId, sessionId, harnessId: "fake", workspace: { id: "w", path: "/p", name: "p" }, title }) as unknown as ChatSnapshot;
const draft = (key: string, pinned = false): Tabs.Tab => ({ key, chatId: null, sessionId: null, harnessId: "fake", workspacePath: "/p", title: key, ...(pinned ? { pinned } : {}) });
const chat = (key: string, pinned = false): Tabs.Tab => ({ key, chatId: key, sessionId: `fake:${key}`, harnessId: "fake", workspacePath: "/p", title: key, ...(pinned ? { pinned } : {}) });
const state = (keys: string, active = 0): Tabs.TabState => ({ tabs: keys.split(" ").map((key) => chat(key.replace("*", ""), key.endsWith("*"))), active });
const as = (s: Tabs.TabState | null) => { if (!s) throw new Error("missing state"); return s; };
const first = tabs.placeChat(tabs.NO_TABS, snap("a"));
const second = tabs.placeChat(first, snap("b"), { newTab: true });
const third = tabs.placeChat(second, snap("c"), { newTab: true });
const rooms = tabs.placeRoomTab(second, { roomId: "r1", title: "One" });
const pinned = setPinned(state("a b c d", 3), 2, true);
const unread = tabs.markUnread(second, new Set(["a", "b"]));
const draftState: Tabs.TabState = { tabs: [chat("a"), chat("b"), draft("draft")], active: 1 };
const sessions = [{ liveChatId: "a", status: "running" as const }, { liveChatId: "b", status: "starting" as const }, { liveChatId: "c", status: "compacting" as const }, { liveChatId: "d", status: "stopping" as const }, { status: "running" as const }, { liveChatId: "e", status: "idle" as const }, { liveChatId: "a", status: "running" as const }];
const stored = { tabs: [chat("a"), { ...chat("b"), pinned: true }, { ...chat("bad"), title: null, unread: true }, null, { harnessId: "fake" }], active: 2 };
// Browser-only key allocation and storage are normalized at this differential boundary. Native callers inject the clock and counter.
function stableKeys(state: Tabs.TabState): Tabs.TabState { return { ...state, tabs: state.tabs.map((tab) => ({ ...tab, key: tab.key === "t00" ? "allocated" : tab.key })) }; }
const storedTabs = (state: Tabs.TabState) => withStorage(() => { const values = new Map<string, string>(); Object.assign(globalThis, { window: { localStorage: { setItem: (key: string, value: string) => values.set(key, value), removeItem: (key: string) => values.delete(key) } } }); tabs.saveTabs(state); return JSON.parse(values.get("awui.tabs.v1") ?? "null"); });
const withStorage = (fn: () => unknown) => { const values = new Map<string, string>(); const previous = globalThis.window; Object.assign(globalThis, { window: { localStorage: { getItem: (key: string) => values.get(key) ?? null, setItem: (key: string, value: string) => values.set(key, value), removeItem: (key: string) => values.delete(key) } } }); try { return fn(); } finally { if (previous === undefined) delete (globalThis as { window?: unknown }).window; else globalThis.window = previous; } };

export const golden: GoldenModule = {
  name: "tabs",
  fns: { noTabs: () => tabs.NO_TABS, draftTab: (...args: Parameters<typeof tabs.draftTab>) => ({ ...tabs.draftTab(...args), key: undefined }), findTab: tabs.findTab, findRoomTab: tabs.findRoomTab, placeTab: (...args: Parameters<typeof tabs.placeTab>) => tabs.placeTab(...args), placeChat: (...args: Parameters<typeof tabs.placeChat>) => tabs.placeChat(...args), syncRoomTitles: tabs.syncRoomTitles, closeTab: tabs.closeTab, syncTab: tabs.syncTab, syncActive: tabs.syncActive, markUnread: (state: Tabs.TabState, finished: string[]) => tabs.markUnread(state, new Set(finished)), runningChats: (...args: Parameters<typeof tabs.runningChats>) => [...tabs.runningChats(...args)], placeRoomTab: (state: Tabs.TabState, roomId: string, title: string) => tabs.placeRoomTab(state, { roomId, title }), loadTabs: (raw: unknown) => withStorage(() => { const values = new Map([["awui.tabs.v1", JSON.stringify(raw)]]); Object.assign(globalThis, { window: { localStorage: { getItem: (key: string) => values.get(key) ?? null } } }); return tabs.loadTabs(); }), saveTabs: storedTabs } as unknown as Record<string, Fn>,
  cases: [
    ["noTabs", []],
    ["draftTab", ["pi", "/tmp/project 🐟"]],
    ["findTab", [second, { chatId: "a", sessionId: null }]],
    ["findTab", [second, { chatId: null, sessionId: "fake:b" }]],
    ["findTab", [second, { chatId: null, sessionId: null }]],
    ["findRoomTab", [rooms, "r1"]],
    ["findRoomTab", [rooms, "absent"]],
    ["placeTab", [tabs.NO_TABS, { chatId: null, sessionId: "fake:new", harnessId: "fake", workspacePath: "/p", title: "Opening" }, { newTab: true }, 5]],
    ["placeTab", [second, { chatId: null, sessionId: "fake:b", harnessId: "fake", workspacePath: "/p", title: "Resumed" }, {}]],
    ["placeChat", [tabs.NO_TABS, snap("a"), 6]],
    ["placeChat", [first, snap("b"), 6]],
    ["placeChat", [second, snap("c"), { newTab: true }, 7]],
    ["placeChat", [second, snap("a2", "fake:a", "Resumed"), { newTab: true }, 7]],
    ["placeChat", [state("a b c d", 1), snap("new"), { newTab: true }, 8]],
    ["placeChat", [draftState, snap("new", "fake:new", "Named"), { background: true, forKey: "draft" }, 8]],
    ["placeChat", [draftState, snap("new2", "fake:new2", "Other"), { background: true, forKey: "stale" }, 9]],
    ["placeChat", [draftState, snap("new3", null, ""), { background: true }, 10]],
    ["placeRoomTab", [second, "r1", "Room One", 11]],
    ["placeRoomTab", [rooms, "r1", "Room renamed"]],
    ["placeRoomTab", [{ ...rooms, active: -1 }, "r2", "After pins", 12]],
    ["placeRoomTab", [{ ...pinned, active: -1 }, "r2", "After pins", 13]],
    ["syncRoomTitles", [tabs.placeRoomTab(rooms, { roomId: "r2", title: "Two" }), [{ id: "r1", name: "Uno" }, { id: "r2", name: "Two" }]]],
    ["syncRoomTitles", [rooms, [{ id: "other", name: "Other" }]]],
    ...[-1, 0, 1, 2, 3, 99].map((index): [string, unknown[]] => ["closeTab", [third, index]]),
    ["closeTab", [first, 0]],
    ["syncTab", [second, { chatId: "a", sessionId: "fake:a2", title: "Renamed" }]],
    ["syncTab", [second, { chatId: "absent", sessionId: null, title: "Nope" }]],
    ["syncActive", [first, snap("a", "fake:a2", "Renamed")]],
    ["syncActive", [second, snap("a", "fake:a", "a")]],
    ["syncActive", [second, snap("absent", "fake:absent", "Nope")]],
    ["syncActive", [second, null]],
    ["markUnread", [second, ["a", "b"]]],
    ["markUnread", [unread, []]],
    ["runningChats", [sessions]],
    ["loadTabs", [stored]],
    ["loadTabs", [{ tabs: [], active: 0 }]],
    ["loadTabs", [{ tabs: [chat("a")], active: 9 }]],
    ["loadTabs", [null]],
    ["loadTabs", [{}]],
    ["loadTabs", [unread]],
    ["saveTabs", [unread]],
    ["saveTabs", [tabs.NO_TABS]],
  ],
};
