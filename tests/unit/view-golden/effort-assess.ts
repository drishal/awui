import { assessOf, orderDescOf, titleOf } from "../../../src/web/effort-assess.js";
import type { Fn, GoldenModule } from "./types.js";

const levels = [["off", "low", "high"], ["", "low", "high"], ["low", "high"], [""], [], ["xhigh", "max"], ["off", "", "high"]];
const cases: Array<[string, unknown[]]> = [];
for (const stops of levels) {
  for (const value of [0, 1, 2, 5, -1]) cases.push(["assessOf", [stops, value]]);
  cases.push(["orderDescOf", [stops]]);
  cases.push(["assessCustom", [stops, 0]]);
  cases.push(["orderCustom", [stops]]);
}
for (const level of ["", "off", "low", "xhigh", "max", "default", "xHigh", "EXTREME"]) cases.push(["titleOf", [level]]);
export const golden: GoldenModule = { name: "effort-assess", fns: {
  assessOf: (stops: string[], value: number) => value < 0 ? null : assessOf(stops, value),
  orderDescOf: (stops: string[]) => orderDescOf(stops),
  assessCustom: (stops: string[], value: number) => assessOf(stops, value, (level) => level === "" ? "Default" : level.toUpperCase()),
  orderCustom: (stops: string[]) => orderDescOf(stops, (level) => level === "" ? "Default" : level.toUpperCase()),
  titleOf,
} as unknown as Record<string, Fn>, cases };
