import { pushJump, turnOffset, vimKey, type VimKey } from "../../../vendor/tern/src/atui/vim.js";
import type { Fn, GoldenModule } from "./types.js";

const key = (name: string, extra: Partial<VimKey> = {}): VimKey => ({ name, sequence: name, ctrl: false, shift: false, meta: false, ...extra });
const keys: VimKey[] = [
  key("j"), key("k"), key("down"), key("up"), key("5"), key("0"), key("g", { sequence: "g" }), key("t"), key("T"),
  key("z"), key("R", { shift: true }), key("o"), key("M", { shift: true }), key("c"), key("Z", { shift: true }),
  key("}"), key("{"), key("]"), key("["), key("i"), key("I", { shift: true }), key("a"), key("A", { shift: true }),
  key("return", { sequence: "\r" }), key("h"), key("l"), key("q"), key("tab", { sequence: "\t" }), key(" ", { name: "space" }),
  key("?"), key(":"), key("/"), key("x"), key("d", { ctrl: true }), key("u", { ctrl: true }), key("f", { ctrl: true }),
  key("b", { ctrl: true }), key("e", { ctrl: true }), key("y", { ctrl: true }), key("o", { ctrl: true }), key("i", { ctrl: true }),
  key("j", { meta: true }),
];
const cases: Array<[string, unknown[]]> = [];
for (const before of ["", "5", "50", "g", "3g", "z", "3z", "Z", "3Z"]) {
  for (const press of keys) cases.push(["vimKey", [press, before]]);
}
for (const [tops, top, count] of [
  [[0, 10, 30], 0, 1], [[0, 10, 30], 0, 2], [[0, 10, 30], 10, -1], [[30, 0, 10], 15, -2],
  [[0, 10], 10, 1], [[0, 10], 0, -1], [[], 0, 1], [[0, 10], 20, -1],
] as Array<[number[], number, number]>) cases.push(["turnOffset", [tops, top, count]]);
for (let at = 0; at < 5; at++) cases.push(["pushJump", [[{ y: 10 }, { y: 20 }, { y: 30 }], at - 2, 99]]);
cases.push(["pushJump", [Array.from({ length: 100 }, (_, y) => ({ y })), 99, 1000]]);
export const golden: GoldenModule = { name: "vim", fns: { vimKey, turnOffset, pushJump } as unknown as Record<string, Fn>, cases };
