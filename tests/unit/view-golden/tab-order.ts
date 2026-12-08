import * as order from "../../../src/web/tab-order.js";
import type { Tab, TabState } from "../../../src/web/tabs.js";
import type { Fn, GoldenModule } from "./types.js";

const tab = (key: string, pinned = false): Tab => ({ key, chatId: key, sessionId: `fake:${key}`, harnessId: "fake", workspacePath: "/p", title: String(key), ...(pinned ? { pinned } : {}) });
const state = (keys: string, active = 0): TabState => ({ tabs: keys.split(" ").map((key) => tab(key.replace("*", ""), key.endsWith("*"))), active });
const rects: order.TabRect[] = [{ left: 0, width: 60 }, { left: 60, width: 60 }, { left: 120, width: 100 }, { left: 220, width: 100 }];
const states = [state("a b c", 1), state("a* b* c d", 3), state("a b* c d*", 1)];
const geometry: Array<[number, TabState]> = states.flatMap((s) => [0, 1, 2, 3].map((from) => [from, s]));

export const golden: GoldenModule = {
  name: "tab-order",
  fns: order as unknown as Record<string, Fn>,
  cases: [
    ...states.map((s): [string, unknown[]] => ["pinnedCount", [s.tabs]]),
    ["pinnedCount", [[]]],
    ...states.map((s): [string, unknown[]] => ["keepGroups", [s.tabs]]),
    ...states.flatMap((s) => [-1, 0, 1, 2, 3, 9].map((index): [string, unknown[]] => ["groupRange", [s.tabs, index]])),
    ["groupRange", [[], 0]],
    ...[-1, 0, 1, 2, 3, 4, 9].flatMap((from): Array<[string, unknown[]]> => [-10, -1, 0, 1, 2, 3, 9].map((to) => ["moveTab", [states[1]!, from, to]])),
    ["moveTab", [states[0]!, 2, 0]],
    ["moveTab", [states[0]!, 1, 1]],
    ...states.flatMap((s) => [-1, 0, 1, 2, 3, 9].flatMap((index): Array<[string, unknown[]]> => [true, false].map((pinned) => ["setPinned", [s, index, pinned]]))),
    ...geometry.flatMap(([from, s]) => [-1000, -110, -60, -40, 0, 10, 70, 110, 1000].flatMap((dx): Array<[string, unknown[]]> => [["dropSlot", [(s as TabState).tabs, rects, from, dx]], ["clampDrag", [(s as TabState).tabs, rects, from, dx]]])),
    ["dropSlot", [state("a b").tabs, rects, 7, 100]],
    ["clampDrag", [state("a b").tabs, rects, 7, 100]],
    ["clampDrag", [state("c d").tabs, [{ left: 0, width: 150 }, { left: 150, width: 330 }], 1, -240]],
    ["dropSlot", [state("c d").tabs, [{ left: 0, width: 150 }, { left: 150, width: 330 }], 1, -240]],
    ...[-1, 0, 1, 2, 3, 4].flatMap((from): Array<[string, unknown[]]> => [-1, 0, 1, 2, 3, 4].flatMap((to): Array<[string, unknown[]]> => [0, 1, 2, 3].map((i): [string, unknown[]] => ["slideOf", [i, from, to]]))),
  ],
};
