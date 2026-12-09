import { VIEW_SLIDE_MS, VIEW_SLIDE_OFFSET, viewSlideDirection } from "../../../src/web/view-slide.js";
import type { Fn, GoldenModule } from "./types.js";

const keys = ["all", "w1", "w2", "", "ALL", " all", "all ", "東京", "0", "null", "undefined", "awui/w-🎨"];
const pairs: Array<[string, string]> = [
  ["all", "w1"], ["w1", "w2"], ["w1", "all"], ["all", "all"], ["w1", "w1"],
  ...keys.flatMap((previous) => keys.map((next): [string, string] => [previous, next])),
];
export const golden: GoldenModule = {
  name: "view-slide",
  fns: { viewSlideDirection, slideMs: () => VIEW_SLIDE_MS, slideOffset: () => VIEW_SLIDE_OFFSET } as unknown as Record<string, Fn>,
  cases: [
    ...pairs.map(([previous, next]): [string, unknown[]] => ["viewSlideDirection", [previous, next]]),
    ["slideMs", []], ["slideOffset", []],
  ],
};
